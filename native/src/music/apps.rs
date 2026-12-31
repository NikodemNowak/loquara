//! Which apps may be touched. Calls and meetings never are.

/// Anywhere in the name. The last one is the browser inside other apps, such as in the calls of Teams and Outlook.
const CALLS: &str = "teams zoom cpthost aomhost slack discord webex ciscocollabhost skype lync facetime avconferenced \
    gotomeeting g2mcomm g2mlauncher ringcentral bluejeans jitsi whatsapp telegram messenger wechat weixin viber chime \
    zoiper linphone microsip 3cx dialpad mattermost lifesize vonage 8x8 phoneexperiencehost yourphone signal-desktop \
    element-desktop rocketchat nextcloud-talk mumble ts3client wickr pexip bigbluebutton msedgewebview2";
/// The whole name, as it is part of too many others.
const CALLS_EXACTLY: &str = "signal element wire atmgr around tuple pop jami ekiga";

/// How the names of a browser begin. It has several, and one of them listens while another one plays.
const BROWSERS: &[(&str, &str)] = &[
    ("chrome", "chrome"),
    ("google-chrome", "chrome"),
    ("google chrome", "chrome"),
    ("chromium", "chrome"),
    ("msedge", "edge"),
    ("microsoft-edge", "edge"),
    ("microsoft edge", "edge"),
    ("microsoftedge", "edge"),
    ("firefox", "firefox"),
    // Firefox in the media controls of Windows.
    ("308046b0af4a39cb", "firefox"),
    ("librewolf", "firefox"),
    ("waterfox", "firefox"),
    ("brave", "brave"),
    ("opera", "opera"),
    ("vivaldi", "vivaldi"),
    ("yandex", "yandex"),
    ("thorium", "thorium"),
    ("safari", "safari"),
    ("com.apple.webkit", "safari"),
];

/// From a path or from the name of a package: `C:\...\Spotify.exe`, `SpotifyAB.SpotifyMusic_x!Spotify` and
/// `/Applications/Spotify.app/Contents/MacOS/Spotify` are all `spotify`.
fn name(app: &str) -> String {
    let app = app.trim().to_lowercase();
    // The helpers of an app are inside of it.
    let app = app.split_once(".app/").map_or(app.as_str(), |(outer, _)| outer);
    let app = app.rsplit(['/', '\\', '!']).next().unwrap_or(app);
    let app = app.strip_suffix(".exe").or_else(|| app.strip_suffix(".app")).unwrap_or(app);
    BROWSERS.iter().find(|(start, _)| app.starts_with(start)).map_or(app, |(_, browser)| browser).to_owned()
}

pub fn is_for_calls(app: &str) -> bool {
    let name = name(app);
    CALLS_EXACTLY.split(' ').any(|whole| name == whole) || CALLS.split(' ').any(|part| name.contains(part))
}

/// For one dictation.
pub struct Rules {
    /// Names of the other apps that listen to the microphone.
    listening: Vec<String>,
}

impl Rules {
    /// `listeners` are the other apps that use a microphone now; one that nobody knows has no name.
    /// None when there may be a call, so that nothing should be touched.
    pub fn new(listeners: Option<Vec<String>>) -> Option<Self> {
        let listeners = listeners?;
        let is_call = |app: &String| app.trim().is_empty() || is_for_calls(app);
        (!listeners.iter().any(is_call)).then(|| Self { listening: listeners.iter().map(|app| name(app)).collect() })
    }

    /// A browser that listens may well be in a meeting.
    pub fn allow(&self, app: &str) -> bool {
        !app.trim().is_empty() && !is_for_calls(app) && !self.listening.contains(&name(app))
    }

    #[cfg(target_os = "macos")]
    pub fn somebody_listens(&self) -> bool {
        !self.listening.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(listeners: &[&str]) -> Option<Rules> {
        Rules::new(Some(listeners.iter().map(|&app| app.to_owned()).collect()))
    }

    #[test]
    fn names_are_found_in_paths_and_packages() {
        for (app, expected) in [
            (r"C:\Users\me\AppData\Roaming\Spotify\Spotify.exe", "spotify"),
            ("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify", "spotify"),
            ("/Applications/Spotify.app/Contents/MacOS/Spotify", "spotify"),
            ("/Applications/zoom.us.app/Contents/MacOS/zoom.us", "zoom.us"),
            ("/Applications/Signal.app/Contents/Frameworks/Signal Helper.app/Contents/MacOS/Signal Helper", "signal"),
            ("/Applications/Google Chrome.app/Contents/Helpers/Google Chrome Helper.app/Contents/MacOS/x", "chrome"),
            ("/System/Library/Frameworks/WebKit.framework/com.apple.WebKit.GPU", "safari"),
            ("chromium-browser", "chrome"),
            ("308046B0AF4A39CB", "firefox"),
            ("firefox.instance_1_23", "firefox"),
        ] {
            assert_eq!(name(app), expected);
        }
    }

    #[test]
    fn calls_are_known() {
        for app in ["ms-teams.exe", "MSTeams_8wekyb3d8bbwe!MSTeams", "Zoom.exe", "Discord", "signal", "WhatsApp.exe"] {
            assert!(is_for_calls(app), "{app}");
        }
        for app in ["Spotify.exe", "vlc", "chrome.exe", "firefox", "Music", "rhythmbox", "popcorn"] {
            assert!(!is_for_calls(app), "{app}");
        }
    }

    #[test]
    fn nothing_is_touched_when_there_may_be_a_call() {
        assert!(rules(&["Zoom.exe"]).is_none());
        assert!(rules(&["obs64.exe", ""]).is_none());
        assert!(Rules::new(None).is_none());
    }

    #[test]
    fn a_browser_that_listens_is_left_alone() {
        let rules = rules(&[r"C:\Program Files\Google\Chrome\Application\chrome.exe"]).unwrap();
        assert!(!rules.allow("chrome.exe") && !rules.allow("Chrome"));
        assert!(rules.allow("firefox.exe") && rules.allow("Spotify.exe"));
        assert!(!rules.allow("Teams.exe") && !rules.allow(""));
    }
}
