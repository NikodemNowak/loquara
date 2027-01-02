//! Settings and notes, as plain files that anybody can read.

use std::fs;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::place::Place;
use crate::{Music, Step};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub shortcut: String,
    /// Codes of the languages somebody speaks, the likeliest first.
    pub languages: Vec<String>,
    /// What happens to it while somebody dictates.
    pub music: Music,
    /// The one the system uses, unless somebody chose another.
    pub microphone: Option<String>,
    /// The overlay shows only the wave, without the words.
    pub overlay_is_small: bool,
    pub overlay_place: Place,
    /// The one somebody writes on, unless they chose another.
    pub overlay_screen: Option<String>,
    /// Where the first start goes on. None when it is over, also for whoever had Loquara before there was one.
    pub welcome: Option<Step>,
    /// Asks GitHub once a day for the newest version number.
    pub check_updates: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            shortcut: if cfg!(target_os = "macos") { "Alt+Space" } else { "Ctrl+Space" }.to_owned(),
            languages: Vec::new(),
            music: Music::Muffle,
            microphone: None,
            overlay_is_small: false,
            overlay_place: Place::default(),
            overlay_screen: None,
            welcome: None,
            check_updates: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Note {
    /// Seconds since 1970; no two notes have the same.
    pub at: u64,
    pub text: String,
    pub language: String,
    pub seconds: u32,
}

impl Note {
    pub fn new(text: String, language: String, seconds: u32) -> Self {
        let at = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs());
        Self { at, text, language, seconds }
    }
}

#[derive(Clone)]
pub struct Store {
    folder: PathBuf,
}

/// The words so far, on the disk in case the program or the computer stops before there is a note.
pub struct Draft {
    file: PathBuf,
    saved: Instant,
    text: String,
}

impl Draft {
    /// So much may be lost.
    const EVERY: Duration = Duration::from_secs(3);

    /// Call it as often as you like.
    pub fn update(&mut self, text: String, seconds: u32) {
        if self.saved.elapsed() < Self::EVERY || text == self.text {
            return;
        }
        self.saved = Instant::now();
        let note = Note::new(text.clone(), String::new(), seconds);
        let written = serde_json::to_vec(&note).map_err(io::Error::from).and_then(|note| replace(&self.file, &note));
        match written {
            Ok(()) => self.text = text,
            Err(reason) => eprintln!("the words so far were not saved: {reason}"),
        }
    }

    pub fn remove(&self) {
        _ = fs::remove_file(&self.file);
    }
}

impl Store {
    pub fn open(folder: PathBuf) -> io::Result<Self> {
        fs::create_dir_all(&folder)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            // Nobody else on this computer may read the notes.
            fs::set_permissions(&folder, fs::Permissions::from_mode(0o700))?;
        }
        Ok(Self { folder })
    }

    /// Its own folder, apart from the other Loquara on this computer.
    pub fn default_folder() -> Option<PathBuf> {
        let from = |name| std::env::var_os(name).map(PathBuf::from);
        let base = if cfg!(windows) {
            from("LOCALAPPDATA")
        } else if cfg!(target_os = "macos") {
            from("HOME").map(|home| home.join("Library/Application Support"))
        } else {
            from("XDG_DATA_HOME").or_else(|| from("HOME").map(|home| home.join(".local/share")))
        };
        Some(base?.join("io.loquara.native"))
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    pub fn models(&self) -> PathBuf {
        self.folder.join("models")
    }

    /// Nobody has used Loquara here yet.
    pub fn is_new(&self) -> bool {
        !self.folder.join("settings.json").exists() && !self.notes_file().exists()
    }

    pub fn settings(&self) -> Settings {
        fs::read(self.folder.join("settings.json"))
            .ok()
            .and_then(|file| serde_json::from_slice(&file).ok())
            .unwrap_or_default()
    }

    pub fn save_settings(&self, settings: &Settings) -> io::Result<()> {
        replace(&self.folder.join("settings.json"), &serde_json::to_vec_pretty(settings)?)
    }

    /// Newest first.
    pub fn notes(&self) -> Vec<Note> {
        // Not as one text: a single broken letter would hide all notes.
        let file = fs::read(self.notes_file()).unwrap_or_default();
        let lines = file.split(|&byte| byte == b'\n');
        let mut notes: Vec<Note> = lines.filter_map(|line| serde_json::from_slice(line).ok()).collect();
        notes.reverse();
        notes
    }

    /// `notes` are those already there, newest first. The new one is among them also when it was not saved.
    pub fn add(&self, notes: &mut Vec<Note>, mut note: Note) -> io::Result<()> {
        note.at = notes.first().map_or(note.at, |newest| note.at.max(newest.at + 1));
        let mut line = serde_json::to_vec(&note)?;
        line.push(b'\n');
        notes.insert(0, note);
        let mut file = private().read(true).write(true).open(self.notes_file())?;
        let end = file.seek(SeekFrom::End(0))?;
        if end > 0 {
            let mut last = [0];
            file.seek(SeekFrom::End(-1))?;
            file.read_exact(&mut last)?;
            if last != *b"\n" {
                // Somebody was interrupted while writing.
                line.insert(0, b'\n');
            }
        }
        // Half a line would spoil the next one as well.
        file.write_all(&line).inspect_err(|_| _ = file.set_len(end))?;
        self.draft().remove();
        Ok(())
    }

    /// Of the dictation that begins.
    pub fn draft(&self) -> Draft {
        Draft { file: self.folder.join("draft.json"), saved: Instant::now(), text: String::new() }
    }

    /// Makes a note of the words that were left when the program ended in the middle of a dictation.
    pub fn recover(&self, notes: &mut Vec<Note>) -> io::Result<bool> {
        let Ok(file) = fs::read(self.draft().file) else { return Ok(false) };
        let Ok(note) = serde_json::from_slice(&file) else { return Ok(false) };
        self.add(notes, note).map(|()| true)
    }

    pub fn delete(&self, notes: &mut Vec<Note>, at: u64) -> io::Result<()> {
        notes.retain(|note| note.at != at);
        self.write(notes)
    }

    fn write(&self, notes: &[Note]) -> io::Result<()> {
        let mut file = Vec::new();
        for note in notes.iter().rev() {
            serde_json::to_writer(&mut file, note)?;
            file.push(b'\n');
        }
        replace(&self.notes_file(), &file)
    }

    /// The same words, understood better.
    pub fn correct(&self, notes: &mut [Note], at: u64, text: String, language: String) -> io::Result<()> {
        if let Some(note) = notes.iter_mut().find(|note| note.at == at) {
            (note.text, note.language) = (text, language);
        }
        self.write(notes)
    }

    fn notes_file(&self) -> PathBuf {
        self.folder.join("notes.jsonl")
    }
}

/// Opens files that only their owner may read.
fn private() -> fs::OpenOptions {
    let mut options = fs::OpenOptions::new();
    options.create(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
}

/// Leaves the old file whole if this is interrupted.
pub fn replace(path: &Path, content: &[u8]) -> io::Result<()> {
    let new = path.with_extension("new");
    let mut file = private().write(true).truncate(true).open(&new)?;
    file.write_all(content)?;
    file.sync_all()?;
    fs::rename(new, path)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    proptest! {
        #![proptest_config(ProptestConfig { cases: 64, failure_persistence: None, ..ProptestConfig::default() })]

        /// As after the power went off while a note was written.
        #[test]
        fn a_damaged_line_costs_only_itself(damage in prop::collection::vec(any::<u8>(), 1..40)) {
            let store = store("damaged");
            let mut notes = Vec::new();
            store.add(&mut notes, Note::new("zażółć".to_owned(), "pl".to_owned(), 1)).unwrap();
            let mut file = fs::read(store.notes_file()).unwrap();
            file.extend(damage);
            fs::write(store.notes_file(), file).unwrap();
            let mut notes = store.notes();
            store.add(&mut notes, Note::new("jaźń".to_owned(), "pl".to_owned(), 1)).unwrap();
            let texts: Vec<String> = store.notes().into_iter().map(|note| note.text).collect();
            prop_assert_eq!(texts, ["jaźń", "zażółć"]);
        }
    }

    fn store(name: &str) -> Store {
        let folder = std::env::temp_dir().join(format!("loquara-{name}-{}", std::process::id()));
        _ = fs::remove_dir_all(&folder);
        Store::open(folder).unwrap()
    }

    #[test]
    fn notes_come_back_newest_first() {
        let store = store("notes");
        let mut notes = store.notes();
        for text in ["one", "two\nlines", "three"] {
            store.add(&mut notes, Note::new(text.to_owned(), "en".to_owned(), 2)).unwrap();
        }
        assert_eq!(store.notes(), notes);
        assert_eq!(notes[0].text, "three");
        let second = notes[1].at;
        store.delete(&mut notes, second).unwrap();
        let left: Vec<String> = store.notes().into_iter().map(|note| note.text).collect();
        assert_eq!(left, ["three", "one"]);
        let first = notes[1].at;
        store.correct(&mut notes, first, "eins".to_owned(), "de".to_owned()).unwrap();
        assert_eq!((&*notes[1].text, &*notes[1].language), ("eins", "de"));
        assert_eq!(store.notes(), notes);
    }

    #[test]
    fn words_of_a_dictation_that_never_ended_become_a_note() {
        let store = store("draft");
        let mut notes = store.notes();
        assert!(!store.recover(&mut notes).unwrap());
        let mut draft = store.draft();
        draft.update("too early".to_owned(), 1);
        for text in ["one", "one two"] {
            draft.saved -= Draft::EVERY;
            draft.update(text.to_owned(), 4);
        }
        assert!(store.recover(&mut notes).unwrap());
        assert_eq!((&*notes[0].text, notes[0].seconds), ("one two", 4));
        assert_eq!(store.notes(), notes);
        assert!(!store.recover(&mut notes).unwrap(), "only once");
        draft.saved -= Draft::EVERY;
        draft.update("discarded".to_owned(), 8);
        draft.remove();
        assert!(!store.recover(&mut notes).unwrap());
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn a_full_disk_is_told() {
        let store = store("full");
        std::os::unix::fs::symlink("/dev/full", store.notes_file()).unwrap();
        let mut notes = Vec::new();
        let error = store.add(&mut notes, Note::new("one".to_owned(), String::new(), 1)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::StorageFull);
        assert_eq!(notes[0].text, "one");
    }

    #[test]
    fn settings_survive_and_broken_ones_are_replaced() {
        let store = store("settings");
        assert_eq!(store.settings(), Settings::default());
        assert!(store.is_new());
        let settings = Settings {
            shortcut: "F9".to_owned(),
            languages: vec!["pl".to_owned()],
            music: Music::Pause,
            microphone: Some("a:b".to_owned()),
            overlay_is_small: true,
            overlay_place: serde_json::from_str(r#"{"x":0.25,"y":0.1}"#).unwrap(),
            overlay_screen: Some("HDMI-1".to_owned()),
            welcome: Some(Step::Shortcut),
            check_updates: false,
        };
        store.save_settings(&settings).unwrap();
        assert!(!store.is_new());
        assert_eq!(store.settings(), settings);
        // From before the overlay and the music had any. Nobody there needs an introduction.
        fs::write(store.folder.join("settings.json"), r#"{"shortcut":"F9","languages":["pl"],"microphone":"a:b"}"#)
            .unwrap();
        let old = Settings {
            music: Music::default(),
            overlay_is_small: false,
            overlay_place: Place::default(),
            overlay_screen: None,
            welcome: None,
            check_updates: true,
            ..settings
        };
        assert_eq!(store.settings(), old);
        fs::write(store.folder.join("settings.json"), "{").unwrap();
        assert_eq!(store.settings(), Settings::default());
    }
}
