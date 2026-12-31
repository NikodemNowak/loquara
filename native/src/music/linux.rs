//! PulseAudio, or PipeWire in its place: `pactl` tells what plays, and `parec` and `pacat` carry the sound to the next
//! room and back. Without them nothing happens. Players are asked over D-Bus.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::thread::{self, JoinHandle, sleep};
use std::time::Duration;

use super::Stop;
use super::apps::Rules;
use super::filter::{Dial, GLIDE, Muffler};
use super::tool::ask;
use super::volumes::{Knob, Volumes};

const PATIENCE: Duration = Duration::from_secs(2);
/// An output that nobody hears. What is muffled plays there, and is recorded from there.
const ROOM: &str = "loquara_muffle";
/// How our own streams are called.
const OURS: &str = "loquara";
const FULL: f32 = 65536.0;
/// Less than this nobody hears.
const SILENT: f32 = 0.01;
const RATE: usize = 48_000;
const CHANNELS: usize = 2;
const PLAYERS: &str = "org.mpris.MediaPlayer2.";

pub struct Ready;

pub fn prepare() -> Option<Ready> {
    Some(Ready)
}

fn pactl(arguments: &[&str]) -> Option<String> {
    ask("pactl", arguments, PATIENCE)
}

/// What an app plays or records.
#[derive(Debug, Default, PartialEq)]
struct Sound {
    index: u32,
    is_paused: bool,
    is_muted: bool,
    /// The output it plays on.
    output: Option<u32>,
    /// For every channel, 1 for full.
    volume: Vec<f32>,
    about: HashMap<String, String>,
}

impl Sound {
    fn tells(&self, what: &str) -> &str {
        self.about.get(what).map_or("", |value| value.trim())
    }

    fn app(&self) -> &str {
        let program = self.tells("application.process.binary");
        if program.is_empty() { self.tells("application.name") } else { program }
    }

    /// Also that of `parec` and `pacat`, and of the microphone.
    fn is_ours(&self) -> bool {
        self.tells("application.process.id") == std::process::id().to_string()
            || self.app().contains(OURS)
            || self.tells("application.name").contains(OURS)
    }

    /// Mixers record everything only to show how loud it is.
    fn is_meter(&self) -> bool {
        self.tells("media.name").to_lowercase().contains("peak detect") || self.app().starts_with("pavucontrol")
    }

    fn is_heard(&self) -> bool {
        !self.is_paused && !self.is_muted && self.volume.iter().any(|&volume| volume > SILENT)
    }
}

/// Reads `pactl list sink-inputs` and `pactl list source-outputs`.
fn parse(list: &str) -> Vec<Sound> {
    let mut sounds: Vec<Sound> = Vec::new();
    for line in list.lines() {
        // Everything about a sound is indented.
        if !line.starts_with(char::is_whitespace) {
            let index = line.rsplit_once('#').and_then(|(_, index)| index.trim().parse().ok());
            sounds.extend(index.map(|index| Sound { index, ..Default::default() }));
            continue;
        }
        let Some(sound) = sounds.last_mut() else { continue };
        if let Some((key, value)) = line.split_once(" = ") {
            sound.about.insert(key.trim().to_owned(), value.trim().trim_matches('"').to_owned());
        } else if let Some((key, value)) = line.trim().split_once(':') {
            match key {
                "Corked" => sound.is_paused = value.trim() == "yes",
                "Mute" => sound.is_muted = value.trim() == "yes",
                "Sink" => sound.output = value.trim().parse().ok(),
                // `front-left: 65536 / 100% / 0.00 dB,   front-right: 32768 /  50% / -18.06 dB`
                "Volume" => {
                    let channel = |text: &str| text.rsplit_once(':')?.1.split('/').next()?.trim().parse::<f32>().ok();
                    sound.volume = value.split(',').filter_map(channel).map(|volume| volume / FULL).collect();
                }
                _ => {}
            }
        }
    }
    sounds
}

fn playing() -> Option<Vec<Sound>> {
    pactl(&["list", "sink-inputs"]).map(|list| parse(&list))
}

/// Numbers and names out of `pactl list short`.
fn parse_short(list: &str) -> Vec<(u32, &str, &str)> {
    let line = |line| {
        let mut columns = str::split(line, '\t');
        Some((columns.next()?.parse().ok()?, columns.next()?, columns.next().unwrap_or_default()))
    };
    list.lines().filter_map(line).collect()
}

fn output_number(name: &str) -> Option<u32> {
    let list = pactl(&["list", "short", "sinks"])?;
    parse_short(&list).into_iter().find(|(_, output, _)| *output == name).map(|(number, ..)| number)
}

pub fn listeners() -> Option<Vec<String>> {
    let sounds = parse(&pactl(&["list", "source-outputs"])?);
    let is_other = |sound: &&Sound| !sound.is_paused && !sound.is_ours() && !sound.is_meter();
    Some(sounds.iter().filter(is_other).map(|sound| sound.app().to_owned()).collect())
}

struct Stream {
    index: u32,
    app: String,
}

impl Knob for Stream {
    /// Numbers change with every start of an app.
    fn key(&self) -> String {
        self.app.clone()
    }

    fn read(&self) -> Option<Vec<f32>> {
        playing()?.into_iter().find(|sound| sound.index == self.index).map(|sound| sound.volume)
    }

    fn turn(&self, volume: &[f32]) {
        // More than full is possible here.
        let volume = volume.iter().map(|volume| ((volume.clamp(0.0, 1.5) * FULL).round() as u32).to_string());
        let arguments: Vec<String> =
            ["set-sink-input-volume".to_owned(), self.index.to_string()].into_iter().chain(volume).collect();
        pactl(&arguments.iter().map(String::as_str).collect::<Vec<_>>());
    }
}

fn is_allowed(sound: &Sound, rules: &Rules) -> bool {
    sound.is_heard() && !sound.is_ours() && rules.allow(sound.app())
}

pub fn knobs(rules: &Rules, muffled: Option<&Muffled>) -> Vec<Box<dyn Knob>> {
    let is_free = |sound: &Sound| {
        is_allowed(sound, rules) && muffled.is_none_or(|muffled| !muffled.homes.contains_key(&sound.index))
    };
    streams(playing().unwrap_or_default().into_iter().filter(is_free))
}

/// Brings back what a crash left in the room, too.
pub fn everything() -> Vec<Box<dyn Knob>> {
    let modules = pactl(&["list", "short", "modules"]).unwrap_or_default();
    for (module, _, settings) in parse_short(&modules) {
        if settings.contains(&format!("sink_name={ROOM}")) {
            tear_down(module, &HashMap::new());
        }
    }
    streams(playing().unwrap_or_default().into_iter())
}

fn streams(sounds: impl Iterator<Item = Sound>) -> Vec<Box<dyn Knob>> {
    sounds.map(|sound| Box::new(Stream { index: sound.index, app: sound.app().to_owned() }) as Box<dyn Knob>).collect()
}

// Players

fn dbus(to: &str, path: &str, method: &str, arguments: &[&str]) -> Option<String> {
    let to = format!("--dest={to}");
    let all: Vec<&str> =
        ["--session", "--print-reply", &to, path, method].into_iter().chain(arguments.iter().copied()).collect();
    ask("dbus-send", &all, PATIENCE)
}

/// Every text in an answer of `dbus-send`.
fn texts(answer: &str) -> impl Iterator<Item = &str> {
    answer.lines().filter_map(|line| line.split_once("string \"")?.1.strip_suffix('"'))
}

fn is(player: &str, status: &str) -> bool {
    let arguments = ["string:org.mpris.MediaPlayer2.Player", "string:PlaybackStatus"];
    dbus(player, "/org/mpris/MediaPlayer2", "org.freedesktop.DBus.Properties.Get", &arguments)
        .is_some_and(|answer| texts(&answer).next() == Some(status))
}

fn tell(player: &str, what: &str) -> bool {
    dbus(player, "/org/mpris/MediaPlayer2", &format!("org.mpris.MediaPlayer2.Player.{what}"), &[]).is_some()
}

/// `org.mpris.MediaPlayer2.firefox.instance_1_23` is `firefox`.
fn player_app(player: &str) -> &str {
    player.strip_prefix(PLAYERS).and_then(|name| name.split('.').next()).unwrap_or_default()
}

/// The players it stopped.
pub fn pause(rules: &Rules) -> Vec<String> {
    let bus = "org.freedesktop.DBus";
    let names = dbus(bus, "/org/freedesktop/DBus", "org.freedesktop.DBus.ListNames", &[]).unwrap_or_default();
    texts(&names)
        .filter(|name| rules.allow(player_app(name)) && is(name, "Playing") && tell(name, "Pause"))
        .map(str::to_owned)
        .collect()
}

pub fn resume(paused: Vec<String>) {
    // Playing or stopped is what somebody wanted meanwhile.
    paused.iter().filter(|player| is(player, "Paused")).for_each(|player| _ = tell(player, "Play"));
}

// The next room

pub struct Muffled {
    /// The room, to be torn down.
    module: Option<u32>,
    room: u32,
    /// The usual output when it began. Another one may be the usual one in the end.
    usual: Option<u32>,
    /// What plays there, and where it played before.
    homes: HashMap<u32, u32>,
    dial: Arc<Dial>,
    recorder: Child,
    player: Child,
    carrier: Option<JoinHandle<()>>,
}

/// Moves everything out of the room and closes it. Without a known home it goes to the usual output.
fn tear_down(module: u32, homes: &HashMap<u32, u32>) {
    if let Some(room) = output_number(ROOM) {
        // Whatever somebody moved elsewhere stays there.
        for sound in playing().unwrap_or_default().iter().filter(|sound| sound.output == Some(room)) {
            let sound_number = sound.index.to_string();
            let is_moved = |to: &str| pactl(&["move-sink-input", &sound_number, to]).is_some();
            if !homes.get(&sound.index).is_some_and(|home| is_moved(&home.to_string())) {
                is_moved("@DEFAULT_SINK@");
            }
        }
    }
    pactl(&["unload-module", &module.to_string()]);
}

/// Starts `parec` or `pacat`.
fn carrier(program: &str, device: Option<&str>, latency: u32) -> Option<Child> {
    Command::new(program)
        .args(["--raw", "--format=float32le", "--rate=48000", "--channels=2"])
        .args(device.map(|device| format!("--device={device}")))
        .arg(format!("--latency-msec={latency}"))
        .arg(format!("--client-name={OURS}-{program}"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()
}

/// Until one of the programs ends.
fn carry(mut from: impl Read, mut to: impl Write, dial: &Dial) {
    let mut muffler = Muffler::new(RATE as u32, CHANNELS);
    let mut samples = [0.0; RATE / 100 * CHANNELS];
    let mut bytes = [0; RATE / 100 * CHANNELS * 4];
    while from.read_exact(&mut bytes).is_ok() {
        for (sample, bytes) in samples.iter_mut().zip(bytes.as_chunks::<4>().0) {
            *sample = f32::from_le_bytes(*bytes);
        }
        muffler.process(&mut samples, dial);
        for (sample, bytes) in samples.iter().zip(bytes.as_chunks_mut::<4>().0) {
            *bytes = sample.to_le_bytes();
        }
        if to.write_all(&bytes).is_err() {
            return;
        }
    }
}

pub fn muffle(rules: &Rules, volumes: &mut Volumes, stop: &Stop) -> Option<Muffled> {
    if !playing()?.iter().any(|sound| is_allowed(sound, rules)) {
        return None;
    }
    let usual = output_number(pactl(&["get-default-sink"])?.trim());
    // The room would outlive this program.
    volumes.write_down();
    let settings = "sink_properties='device.description=Loquara priority.session=0 priority.driver=0'";
    let module = pactl(&["load-module", "module-null-sink", &format!("sink_name={ROOM}"), settings])?;
    let module = module.trim().parse().ok()?;
    let build = || {
        let room = output_number(ROOM)?;
        let mut recorder = carrier("parec", Some(&format!("{ROOM}.monitor")), 10)?;
        // Without a device it follows the usual output, as other apps do.
        let Some(mut player) = carrier("pacat", None, 20) else {
            _ = recorder.kill();
            _ = recorder.wait();
            return None;
        };
        let (from, to) = (recorder.stdout.take()?, player.stdin.take()?);
        let dial = Arc::new(Dial::default());
        dial.is_audible.store(true, Relaxed);
        let for_carrier = dial.clone();
        let carrier = thread::spawn(move || carry(from, to, &for_carrier));
        let homes = HashMap::new();
        Some(Muffled { module: Some(module), room, usual, homes, dial, recorder, player, carrier: Some(carrier) })
    };
    let Some(mut muffled) = build() else {
        tear_down(module, &HashMap::new());
        return None;
    };
    // Until both programs are connected.
    if stop.comes_within(Duration::from_millis(80)) || !muffled.look(rules, volumes, stop) {
        return None;
    }
    muffled.dial.is_muffled.store(true, Relaxed);
    Some(muffled)
}

impl Muffled {
    /// Brings in what began to play. False when nothing is carried any more.
    pub fn look(&mut self, rules: &Rules, _: &mut Volumes, _: &Stop) -> bool {
        for sound in playing().unwrap_or_default() {
            // Somebody who moves it out of the room does not want it there.
            if self.homes.contains_key(&sound.index) || !is_allowed(&sound, rules) {
                continue;
            }
            if let Some(home) = sound.output.filter(|&home| home != self.room)
                && pactl(&["move-sink-input", &sound.index.to_string(), ROOM]).is_some()
            {
                self.homes.insert(sound.index, home);
            }
        }
        self.carrier.as_ref().is_some_and(|carrier| !carrier.is_finished())
    }

    /// Opens the door and lets everybody out.
    pub fn open(&mut self) {
        self.dial.is_muffled.store(false, Relaxed);
        sleep(Duration::from_secs_f32(GLIDE + 0.05));
        self.leave();
    }

    fn leave(&mut self) {
        if let Some(module) = self.module.take() {
            // What played on the usual output goes to the one that is usual now.
            self.homes.retain(|_, home| Some(*home) != self.usual);
            tear_down(module, &self.homes);
        }
    }
}

impl Drop for Muffled {
    fn drop(&mut self) {
        self.leave();
        for program in [&mut self.recorder, &mut self.player] {
            _ = program.kill();
            _ = program.wait();
        }
        if let Some(carrier) = self.carrier.take() {
            _ = carrier.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = r#"Sink Input #42
	Driver: protocol-native.c
	Sink: 1
	Sample Specification: float32le 2ch 44100Hz
	Format: pcm, format.sample_format = "\"float32le\""  format.rate = "44100"
	Corked: no
	Mute: no
	Volume: front-left: 65536 / 100% / 0.00 dB,   front-right: 32768 /  50% / -18.06 dB
	        balance -0.50
	Properties:
		media.name = "Song: the best = of"
		application.name = "Spotify"
		application.process.id = "4242"
		application.process.binary = "spotify"

Sink Input #43
	Corked: yes
	Volume: mono: 45875 /  70% / -9.29 dB
	Properties:
		application.name = "Firefox"

Sink Input #44
	Corked: no
	Mute: no
	Volume: mono: 65536 / 100% / 0.00 dB
	Properties:
		application.name = "loquara-pacat"
		application.process.binary = "pacat"
"#;

    #[test]
    fn sounds_are_read() {
        let sounds = parse(LIST);
        let [spotify, firefox, ours] = &sounds[..] else { panic!("{sounds:?}") };
        assert_eq!((spotify.index, spotify.output, spotify.app()), (42, Some(1), "spotify"));
        assert_eq!(spotify.volume, [1.0, 0.5]);
        assert_eq!(spotify.tells("media.name"), "Song: the best = of");
        assert!(spotify.is_heard() && !spotify.is_ours());
        assert_eq!((firefox.app(), firefox.is_heard()), ("Firefox", false));
        assert!(ours.is_ours());
        assert!(parse("").is_empty());
    }

    #[test]
    fn meters_do_not_listen() {
        let list = "Source Output #7\n\tProperties:\n\t\tmedia.name = \"Peak detect\"\nSource Output #8\n\tProperties:\n\t\tapplication.process.binary = \"zoom\"\n";
        let sounds = parse(list);
        assert!(sounds[0].is_meter() && !sounds[1].is_meter());
    }

    #[test]
    fn answers_are_read() {
        let modules =
            "6\tmodule-alsa-card\tdevice_id=0\t\n536870913\tmodule-null-sink\tsink_name=loquara_muffle\t\nnothing";
        let expected =
            [(6, "module-alsa-card", "device_id=0"), (536870913, "module-null-sink", "sink_name=loquara_muffle")];
        assert_eq!(parse_short(modules), expected);
        let names = "method return time=1\n   array [\n      string \":1.7\"\n      string \"org.mpris.MediaPlayer2.vlc\"\n   ]";
        assert_eq!(texts(names).collect::<Vec<_>>(), [":1.7", "org.mpris.MediaPlayer2.vlc"]);
        assert_eq!(texts("   variant       string \"Playing\"").next(), Some("Playing"));
        assert_eq!(player_app("org.mpris.MediaPlayer2.firefox.instance_1_84"), "firefox");
        assert_eq!(player_app("org.freedesktop.DBus"), "");
    }
}
