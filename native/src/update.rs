//! Checks GitHub Releases once a day and installs verified updates when the user asks.

use std::fmt;
use std::fs::{self, DirBuilder, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ring::signature::{ED25519, UnparsedPublicKey};
use serde::Deserialize;
use sha2::{Digest, Sha256};

/// First check after the app starts.
pub const FIRST_CHECK: Duration = Duration::from_secs(5 * 60);
/// Minimum time between automatic checks.
pub const CHECK_EVERY: Duration = Duration::from_secs(24 * 60 * 60);
/// Flag passed to the temporary copy of the app that applies an update after the old process exits.
pub const APPLY_ARG: &str = "--apply-update";
/// Flag passed to the restarted app so it removes the private temporary folder.
pub const CLEANUP_ARG: &str = "--cleanup-update";

pub const RELEASE_PAGE: &str = "https://github.com/NikodemNowak/loquara/releases/latest";
const API_LATEST: &str = "https://api.github.com/repos/NikodemNowak/loquara/releases/latest";
const DOWNLOAD_PREFIX: &str = "https://github.com/NikodemNowak/loquara/releases/download/";
const TAG_PAGE_PREFIX: &str = "https://github.com/NikodemNowak/loquara/releases/tag/";
const REPO_DOWNLOAD_PATH: &str = "/NikodemNowak/loquara/releases/download/";
const ALLOWED_HOSTS: [&str; 3] =
    ["github.com", "objects.githubusercontent.com", "release-assets.githubusercontent.com"];

const SUMS_ASSET: &str = "SHA256SUMS";
const SIGNATURE_ASSET: &str = "SHA256SUMS.sig";
/// The public half of the key that signs releases, see `tools/release-key.mjs`.
const RELEASE_KEY: &str = include_str!("../packaging/update-key.txt");
const MAX_API_BYTES: u64 = 512 * 1024;
const MAX_SUMS_BYTES: u64 = 64 * 1024;
const MAX_SIGNATURE_BYTES: u64 = 1024;
const MAX_ASSET_BYTES: u64 = 200 * 1024 * 1024;
const MAX_REDIRECTS: usize = 5;
const API_TIMEOUT: Duration = Duration::from_secs(15);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(300);
const WAIT_EXIT_TIMEOUT: Duration = Duration::from_secs(30);
const BUFFER: usize = 64 * 1024;
const TEMP_PREFIX: &str = "loquara-update-";
const CHECK_FILE: &str = "update-check";

#[cfg(windows)]
const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\io.loquara.native";
#[cfg(windows)]
const FILE_SHARE_READ: u32 = 1;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
}

impl Version {
    pub fn current() -> Self {
        Self::parse(env!("CARGO_PKG_VERSION")).unwrap_or(Self { major: 0, minor: 0, patch: 0 })
    }

    /// Parses `MAJOR.MINOR.PATCH` with an optional single leading `v` or `V`.
    pub fn parse(raw: &str) -> Option<Self> {
        let stripped = raw.strip_prefix('v').or_else(|| raw.strip_prefix('V')).unwrap_or(raw);
        let mut parts = stripped.split('.');
        let major = parse_part(parts.next()?)?;
        let minor = parse_part(parts.next()?)?;
        let patch = parse_part(parts.next()?)?;
        if parts.next().is_some() {
            return None;
        }
        Some(Self { major, minor, patch })
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

fn parse_part(part: &str) -> Option<u64> {
    if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    part.parse().ok()
}

/// How this copy of Loquara updates itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Installed by our NSIS setup; run the verified setup silently into `install_dir`.
    WindowsSetup { install_dir: PathBuf },
    /// Standalone Windows executable; replace it carefully and restart.
    WindowsPortable { exe: PathBuf },
    /// macOS `.app` bundle in a folder the user may write to.
    MacDmg { app_bundle: PathBuf },
    /// Package-manager install, read-only location, or unsupported layout.
    OpenPage,
}

impl Action {
    pub fn asset_name(&self) -> Option<&'static str> {
        match self {
            Self::WindowsSetup { .. } => Some("Loquara-Windows-x64-setup.exe"),
            Self::WindowsPortable { .. } => Some("Loquara-Windows-x64.exe"),
            Self::MacDmg { .. } => Some("Loquara-macOS-arm64.dmg"),
            Self::OpenPage => None,
        }
    }

    pub fn opens_page(&self) -> bool {
        matches!(self, Self::OpenPage)
    }
}

/// Pure decision helper for Windows.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub fn decide_windows(exe: &Path, uninstall_dir: Option<&Path>, has_uninstaller: bool, dir_writable: bool) -> Action {
    if let Some(dir) = uninstall_dir
        && has_uninstaller
        && same_path(exe, &dir.join("Loquara.exe"))
    {
        return Action::WindowsSetup { install_dir: dir.to_path_buf() };
    }
    if dir_writable { Action::WindowsPortable { exe: exe.to_path_buf() } } else { Action::OpenPage }
}

/// Pure decision helper for macOS.
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
pub fn decide_macos(exe: &Path, writable: bool) -> Action {
    if writable && let Some(app_bundle) = find_app_bundle(exe) {
        return Action::MacDmg { app_bundle };
    }
    Action::OpenPage
}

/// Finds the enclosing `*.app` bundle for `<bundle>.app/Contents/MacOS/<exe>`.
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
pub fn find_app_bundle(exe: &Path) -> Option<PathBuf> {
    let macos = exe.parent()?;
    if macos.file_name()?.to_str()? != "MacOS" {
        return None;
    }
    let contents = macos.parent()?;
    if contents.file_name()?.to_str()? != "Contents" {
        return None;
    }
    let bundle = contents.parent()?;
    let name = bundle.file_name()?.to_str()?;
    name.ends_with(".app").then(|| bundle.to_path_buf())
}

/// Without a key nothing can be trusted, so the button only opens the page.
pub fn detect_action(source: &Source) -> Action {
    if !source.is_rehearsal() && from_hex::<32>(RELEASE_KEY).is_none() {
        return Action::OpenPage;
    }
    let Ok(exe) = std::env::current_exe() else { return Action::OpenPage };
    let exe = fs::canonicalize(&exe).unwrap_or(exe);
    detect_action_for(&exe)
}

#[cfg(windows)]
fn detect_action_for(exe: &Path) -> Action {
    let uninstall_dir = read_uninstall_dir();
    let has_uninstaller = uninstall_dir.as_ref().is_some_and(|dir| dir.join("Uninstall.exe").is_file());
    let dir_writable = exe.parent().is_some_and(is_dir_writable);
    decide_windows(exe, uninstall_dir.as_deref(), has_uninstaller, dir_writable)
}

#[cfg(target_os = "macos")]
fn detect_action_for(exe: &Path) -> Action {
    let Some(bundle) = find_app_bundle(exe) else { return Action::OpenPage };
    let writable = bundle.parent().is_some_and(is_dir_writable) && is_dir_writable(&bundle);
    decide_macos(exe, writable)
}

#[cfg(not(any(windows, target_os = "macos")))]
fn detect_action_for(_exe: &Path) -> Action {
    Action::OpenPage
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn same_path(a: &Path, b: &Path) -> bool {
    let normalize = |path: &Path| {
        let s = path.to_string_lossy().replace('/', "\\");
        let s = s.strip_prefix(r"\\?\").unwrap_or(&s);
        s.trim_end_matches('\\').to_lowercase()
    };
    normalize(a) == normalize(b)
}

#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
fn is_dir_writable(dir: &Path) -> bool {
    let count = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let probe = dir.join(format!(".loquara-probe-{}-{count}", std::process::id()));
    let created = fs::OpenOptions::new().create_new(true).write(true).open(&probe);
    match created {
        Ok(file) => {
            drop(file);
            _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

#[cfg(windows)]
fn read_uninstall_dir() -> Option<PathBuf> {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};

    let read = |name: &str| {
        let key: Vec<u16> = UNINSTALL_KEY.encode_utf16().chain([0]).collect();
        let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
        let mut buf = [0u16; 1024];
        let mut size = size_of_val(&buf) as u32;
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                buf.as_mut_ptr().cast(),
                &mut size,
            )
        };
        if status != ERROR_SUCCESS {
            return None;
        }
        let text = String::from_utf16_lossy(buf.split(|&ch| ch == 0).next().unwrap_or_default());
        let trimmed = text.trim().trim_matches('"');
        Path::new(trimmed).parent().map(|parent| fs::canonicalize(parent).unwrap_or_else(|_| parent.to_path_buf()))
    };
    read("UninstallString").or_else(|| read("DisplayIcon"))
}

/// Information about a newer release found on GitHub.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Available {
    pub version: Version,
    pub tag: String,
    pub page_url: String,
    pub sums_url: String,
    pub assets: Vec<(String, String)>,
}

impl Available {
    pub fn asset_url(&self, name: &str) -> Option<&str> {
        self.assets.iter().find(|(asset, _)| asset == name).map(|(_, url)| url.as_str())
    }
}

/// Base URLs; only `rehearsal` builds may point at a local loopback server.
#[derive(Debug, Clone)]
pub struct Source {
    api_url: String,
    download_prefix: String,
    #[cfg(feature = "rehearsal")]
    local_base: Option<String>,
}

impl Source {
    pub fn github() -> Self {
        Self {
            api_url: API_LATEST.to_owned(),
            download_prefix: DOWNLOAD_PREFIX.to_owned(),
            #[cfg(feature = "rehearsal")]
            local_base: None,
        }
    }

    pub fn from_env() -> Self {
        #[cfg(feature = "rehearsal")]
        if let Ok(base) = std::env::var("LOQUARA_UPDATE_URL")
            && let Some(source) = Self::rehearsal(&base)
        {
            return source;
        }
        Self::github()
    }

    #[cfg(feature = "rehearsal")]
    pub fn rehearsal(base: &str) -> Option<Self> {
        let trimmed = base.trim_end_matches('/');
        if !is_local_http_url(trimmed) {
            return None;
        }
        Some(Self {
            api_url: format!("{trimmed}/repos/NikodemNowak/loquara/releases/latest"),
            download_prefix: format!("{trimmed}{REPO_DOWNLOAD_PATH}"),
            local_base: Some(trimmed.to_owned()),
        })
    }

    #[cfg(feature = "rehearsal")]
    pub fn is_rehearsal(&self) -> bool {
        self.local_base.is_some()
    }

    #[cfg(not(feature = "rehearsal"))]
    pub fn is_rehearsal(&self) -> bool {
        false
    }
}

#[derive(Deserialize)]
struct ReleaseJson {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<AssetJson>,
}

#[derive(Deserialize)]
struct AssetJson {
    name: String,
    browser_download_url: String,
}

#[derive(Debug)]
pub enum UpdateError {
    Network(String),
    InvalidResponse(String),
    TooLarge,
    ChecksumMismatch,
    WrongSignature,
    MissingAsset(&'static str),
    Io(io::Error),
    Launch(String),
}

impl fmt::Display for UpdateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Network(reason) => write!(f, "network error: {reason}"),
            Self::InvalidResponse(reason) => write!(f, "invalid release data: {reason}"),
            Self::TooLarge => f.write_str("file exceeds size limit"),
            Self::ChecksumMismatch => f.write_str("checksum verification failed"),
            Self::WrongSignature => f.write_str("the release is not signed by Loquara"),
            Self::MissingAsset(name) => write!(f, "missing asset: {name}"),
            Self::Io(error) => write!(f, "io error: {error}"),
            Self::Launch(reason) => write!(f, "could not start installer: {reason}"),
        }
    }
}

impl From<io::Error> for UpdateError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// Checks whether a newer release is available. Returns `Ok(None)` when up to date or newer is invalid.
pub fn check(source: &Source, current: Version) -> Result<Option<Available>, UpdateError> {
    let body = fetch_bytes(&source.api_url, source, MAX_API_BYTES, API_TIMEOUT, true)?;
    let release: ReleaseJson =
        serde_json::from_slice(&body).map_err(|e| UpdateError::InvalidResponse(e.to_string()))?;
    if release.draft || release.prerelease {
        return Ok(None);
    }
    let Some(version) = Version::parse(&release.tag_name) else {
        return Ok(None);
    };
    if version <= current {
        return Ok(None);
    }
    if !has_safe_tag_chars(&release.tag_name) {
        return Err(UpdateError::InvalidResponse("unsafe tag characters".to_owned()));
    }
    let expected_prefix = format!("{}{}/", source.download_prefix, release.tag_name);
    let mut assets = Vec::new();
    let mut sums_url = None;
    for asset in release.assets {
        let expected_url = format!("{expected_prefix}{}", asset.name);
        if asset.browser_download_url == expected_url && is_safe_asset_name(&asset.name) {
            if asset.name == SUMS_ASSET {
                sums_url = Some(asset.browser_download_url);
            } else {
                assets.push((asset.name, asset.browser_download_url));
            }
        }
    }
    let sums_url = sums_url.ok_or(UpdateError::MissingAsset(SUMS_ASSET))?;
    let page_url = format!("{TAG_PAGE_PREFIX}{}", release.tag_name);
    Ok(Some(Available { version, tag: release.tag_name, page_url, sums_url, assets }))
}

fn release_key(source: &Source) -> Result<[u8; 32], UpdateError> {
    #[cfg(feature = "rehearsal")]
    if let Some(base) = &source.local_base {
        let key = ureq::get(&format!("{base}/key")).call().map_err(|e| UpdateError::Network(e.to_string()))?;
        return from_hex(&key.into_string()?).ok_or(UpdateError::WrongSignature);
    }
    let _ = source;
    from_hex(RELEASE_KEY).ok_or(UpdateError::WrongSignature)
}

/// The tag is signed too, so that an old release cannot be passed off as a new one.
fn is_signed(key: &[u8; 32], tag: &str, sums: &[u8], signature: &[u8]) -> bool {
    let Some(signature) = std::str::from_utf8(signature).ok().and_then(from_hex::<64>) else { return false };
    let message = [format!("loquara release {tag}\n").as_bytes(), sums].concat();
    UnparsedPublicKey::new(&ED25519, key).verify(&message, &signature).is_ok()
}

fn from_hex<const N: usize>(text: &str) -> Option<[u8; N]> {
    let text = text.trim();
    if text.len() != 2 * N || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = [0; N];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(text.get(2 * i..2 * i + 2)?, 16).ok()?;
    }
    Some(out)
}

/// Parses a `SHA256SUMS` file and returns the lowercase hex SHA-256 for `expected_name`.
pub fn find_checksum(sums: &str, expected_name: &str) -> Option<String> {
    let mut found: Option<String> = None;
    for line in sums.lines() {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if line.is_empty() {
            continue;
        }
        let bytes = line.as_bytes();
        if bytes.len() < 67 || bytes.get(64) != Some(&b' ') {
            continue;
        }
        if !matches!(bytes.get(65), Some(b' ' | b'*')) {
            continue;
        }
        let Some(hash_str) = line.get(..64) else { continue };
        let Some(name) = line.get(66..) else { continue };
        if !hash_str.bytes().all(|b| b.is_ascii_hexdigit()) {
            continue;
        }
        if name.is_empty() || name.contains('/') || name.contains('\\') {
            continue;
        }
        if name == expected_name {
            if found.is_some() {
                return None;
            }
            found = Some(hash_str.to_ascii_lowercase());
        }
    }
    found
}

/// Compares two hex digests without early return.
fn digests_equal(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.bytes().zip(b.bytes()) {
        diff |= x.to_ascii_lowercase() ^ y.to_ascii_lowercase();
    }
    diff == 0
}

fn sha256_file(file: &mut File) -> io::Result<String> {
    file.seek(SeekFrom::Start(0))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; BUFFER];
    loop {
        match file.read(&mut buf) {
            Ok(0) => break,
            Ok(count) => hasher.update(buf.get(..count).unwrap_or_default()),
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            Err(err) => return Err(err),
        }
    }
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// A verified update sitting in a private temporary folder, locked read-only against modification.
pub struct Prepared {
    pub dir: PathBuf,
    pub file: PathBuf,
    pub sha256: String,
    /// Held open (with `FILE_SHARE_READ` on Windows) so the file cannot change before launch.
    _lock: File,
}

impl Prepared {
    pub fn cleanup(self) {
        let dir = self.dir.clone();
        drop(self);
        _ = fs::remove_dir_all(&dir);
    }
}

/// Downloads the release asset into a private temp folder and verifies its SHA-256 against the signed `SHA256SUMS`.
pub fn prepare_update(source: &Source, update: &Available, action: &Action) -> Result<Prepared, UpdateError> {
    let asset_name = action.asset_name().ok_or(UpdateError::MissingAsset("installer"))?;
    let asset_url = update.asset_url(asset_name).ok_or(UpdateError::MissingAsset(asset_name))?;
    let sums_bytes = fetch_bytes(&update.sums_url, source, MAX_SUMS_BYTES, API_TIMEOUT, false)?;
    let signature_url = update.asset_url(SIGNATURE_ASSET).ok_or(UpdateError::MissingAsset(SIGNATURE_ASSET))?;
    let signature = fetch_bytes(signature_url, source, MAX_SIGNATURE_BYTES, API_TIMEOUT, false)?;
    if !is_signed(&release_key(source)?, &update.tag, &sums_bytes, &signature) {
        return Err(UpdateError::WrongSignature);
    }
    let sums_text = String::from_utf8(sums_bytes).map_err(|e| UpdateError::InvalidResponse(e.to_string()))?;
    let expected_hash = find_checksum(&sums_text, asset_name)
        .ok_or_else(|| UpdateError::InvalidResponse(format!("no checksum for {asset_name}")))?;

    let dir = create_private_temp_dir()?;
    let target = dir.join(asset_name);
    let result = download_and_verify(asset_url, source, &target, &expected_hash);
    match result {
        Ok(lock) => Ok(Prepared { dir, file: target, sha256: expected_hash, _lock: lock }),
        Err(err) => {
            _ = fs::remove_dir_all(&dir);
            Err(err)
        }
    }
}

fn download_and_verify(url: &str, source: &Source, target: &Path, expected_hash: &str) -> Result<File, UpdateError> {
    let response = get_following_allowed(url, source, DOWNLOAD_TIMEOUT, false)?;
    let mut out = open_new_private(target)?;
    let mut reader = response.into_reader().take(MAX_ASSET_BYTES + 1);
    let mut total = 0u64;
    let mut buf = vec![0u8; BUFFER];
    loop {
        let count = reader.read(&mut buf).map_err(|e| UpdateError::Network(e.to_string()))?;
        if count == 0 {
            break;
        }
        total += count as u64;
        if total > MAX_ASSET_BYTES {
            return Err(UpdateError::TooLarge);
        }
        out.write_all(buf.get(..count).unwrap_or_default())?;
    }
    if total == 0 {
        return Err(UpdateError::InvalidResponse("empty download".to_owned()));
    }
    out.sync_all()?;
    drop(out);

    // Reopen read-only (blocking writes/deletes on Windows) and verify on this exact handle.
    let mut locked = open_locked_read(target)?;
    let actual = sha256_file(&mut locked)?;
    if !digests_equal(&actual, expected_hash) {
        return Err(UpdateError::ChecksumMismatch);
    }
    Ok(locked)
}

/// Launches the verified installer helper and returns `Ok(())` when the app should quit now.
pub fn start_install(prepared: Prepared, action: &Action) -> Result<(), UpdateError> {
    let result = match action {
        Action::WindowsSetup { install_dir } => start_windows_setup(&prepared, install_dir),
        Action::WindowsPortable { exe } => start_windows_portable(&prepared, exe),
        Action::MacDmg { app_bundle } => start_macos_dmg(&prepared, app_bundle),
        Action::OpenPage => Err(UpdateError::Launch("no installer for this platform".to_owned())),
    };
    if result.is_err() {
        prepared.cleanup();
    }
    result
}

#[cfg_attr(not(windows), allow(dead_code))]
fn start_windows_setup(prepared: &Prepared, install_dir: &Path) -> Result<(), UpdateError> {
    let helper = copy_helper(&prepared.dir)?;
    let target_exe = install_dir.join("Loquara.exe");
    let pid = std::process::id().to_string();
    Command::new(&helper)
        .arg(APPLY_ARG)
        .arg("setup")
        .arg(pid)
        .arg(&prepared.file)
        .arg(&target_exe)
        .arg(&prepared.sha256)
        .arg(&prepared.dir)
        .spawn()
        .map_err(|e| UpdateError::Launch(e.to_string()))?;
    // Keep `_lock` briefly dropped only after spawn; the helper verifies the hash on its own locked handle.
    Ok(())
}

#[cfg_attr(not(windows), allow(dead_code))]
fn start_windows_portable(prepared: &Prepared, exe: &Path) -> Result<(), UpdateError> {
    let helper = copy_helper(&prepared.dir)?;
    let pid = std::process::id().to_string();
    Command::new(&helper)
        .arg(APPLY_ARG)
        .arg("portable")
        .arg(pid)
        .arg(&prepared.file)
        .arg(exe)
        .arg(&prepared.sha256)
        .arg(&prepared.dir)
        .spawn()
        .map_err(|e| UpdateError::Launch(e.to_string()))?;
    Ok(())
}

#[cfg(target_os = "macos")]
fn start_macos_dmg(prepared: &Prepared, app_bundle: &Path) -> Result<(), UpdateError> {
    let mount = prepared.dir.join("mount");
    fs::create_dir(&mount)?;
    let status = Command::new("hdiutil")
        .args(["attach", "-nobrowse", "-readonly", "-noverify", "-mountpoint"])
        .arg(&mount)
        .arg(&prepared.file)
        .status()
        .map_err(|e| UpdateError::Launch(e.to_string()))?;
    if !status.success() {
        return Err(UpdateError::Launch("could not mount disk image".to_owned()));
    }
    let staged = stage_macos_app(&mount, app_bundle);
    _ = Command::new("hdiutil").args(["detach", "-quiet"]).arg(&mount).status();
    let staged = staged?;

    let helper = match copy_helper(&prepared.dir) {
        Ok(helper) => helper,
        Err(err) => {
            _ = fs::remove_dir_all(&staged);
            return Err(err);
        }
    };
    let pid = std::process::id().to_string();
    let spawned = Command::new(&helper)
        .arg(APPLY_ARG)
        .arg("mac")
        .arg(pid)
        .arg(&staged)
        .arg(app_bundle)
        .arg(&prepared.dir)
        .spawn();
    if let Err(err) = spawned {
        _ = fs::remove_dir_all(&staged);
        return Err(UpdateError::Launch(err.to_string()));
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn stage_macos_app(mount: &Path, target_bundle: &Path) -> Result<PathBuf, UpdateError> {
    let source_app = mount.join("Loquara.app");
    if !source_app.join("Contents/MacOS/loquara").is_file() {
        return Err(UpdateError::InvalidResponse("disk image has no Loquara.app".to_owned()));
    }
    let parent = target_bundle.parent().ok_or_else(|| UpdateError::Launch("no parent folder".to_owned()))?;
    let staged = parent.join(format!(".Loquara-new-{}.app", std::process::id()));
    _ = fs::remove_dir_all(&staged);
    let copied =
        Command::new("ditto").arg(&source_app).arg(&staged).status().map_err(|e| UpdateError::Launch(e.to_string()))?;
    if !copied.success() || !staged.join("Contents/MacOS/loquara").is_file() {
        _ = fs::remove_dir_all(&staged);
        return Err(UpdateError::Launch("could not copy Loquara.app".to_owned()));
    }
    let verified = Command::new("codesign")
        .args(["--verify", "--strict"])
        .arg(&staged)
        .status()
        .map_err(|e| UpdateError::Launch(e.to_string()))?;
    if !verified.success() {
        _ = fs::remove_dir_all(&staged);
        return Err(UpdateError::InvalidResponse("application signature check failed".to_owned()));
    }
    Ok(staged)
}

#[cfg(not(target_os = "macos"))]
fn start_macos_dmg(_prepared: &Prepared, _app_bundle: &Path) -> Result<(), UpdateError> {
    Err(UpdateError::Launch("macOS updates run only on macOS".to_owned()))
}

fn copy_helper(dir: &Path) -> Result<PathBuf, UpdateError> {
    let current = std::env::current_exe()?;
    let helper = dir.join(if cfg!(windows) { "loquara-updater.exe" } else { "loquara-updater" });
    fs::copy(&current, &helper)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&helper, fs::Permissions::from_mode(0o700))?;
    }
    Ok(helper)
}

/// Runs inside the temporary helper binary to wait for the old process, apply the update, and relaunch.
pub fn apply_from_args() {
    let args: Vec<String> = std::env::args().collect();
    let Some(pos) = args.iter().position(|a| a == APPLY_ARG) else { return };
    let rest = args.get(pos + 1..).unwrap_or_default();
    let Some(kind) = rest.first().map(String::as_str) else { return };
    let Some(pid) = rest.get(1).and_then(|s| s.parse::<u32>().ok()) else { return };
    let (Some(src), Some(dst)) = (rest.get(2).map(PathBuf::from), rest.get(3).map(PathBuf::from)) else { return };

    if !wait_for_exit(pid) {
        // A dictation started at the last moment, so the app stayed open: change nothing under it.
        if kind == "mac" {
            _ = fs::remove_dir_all(&src);
        }
        return;
    }

    let ok = match kind {
        "setup" => {
            let (Some(expected), Some(dir)) = (rest.get(4), rest.get(5).map(PathBuf::from)) else { return };
            apply_setup(&src, &dst, expected, &dir)
        }
        "portable" => {
            let (Some(expected), Some(dir)) = (rest.get(4), rest.get(5).map(PathBuf::from)) else { return };
            apply_portable(&src, &dst, expected, &dir)
        }
        "mac" => {
            let Some(dir) = rest.get(4).map(PathBuf::from) else { return };
            apply_mac(&src, &dst, &dir)
        }
        _ => false,
    };

    if !ok {
        open_page(RELEASE_PAGE);
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
fn apply_setup(setup: &Path, target_exe: &Path, expected_hash: &str, temp_dir: &Path) -> bool {
    let Ok(mut locked) = open_locked_read(setup) else { return false };
    let ok_hash = sha256_file(&mut locked).is_ok_and(|hash| digests_equal(&hash, expected_hash));
    if !ok_hash {
        drop(locked);
        _ = fs::remove_file(setup);
        return false;
    }
    let mut cmd = Command::new(setup);
    cmd.arg("/S");
    #[cfg(windows)]
    if let Some(dir) = target_exe.parent() {
        let dir_str = dir.to_string_lossy();
        let trimmed = if dir_str.len() > 3 { dir_str.trim_end_matches('\\') } else { &dir_str };
        std::os::windows::process::CommandExt::raw_arg(&mut cmd, format!("/D={trimmed}"));
    }
    let success = cmd.status().is_ok_and(|status| status.success());
    drop(locked);
    _ = fs::remove_file(setup);
    if target_exe.is_file() {
        let mut launch = Command::new(target_exe);
        launch.arg(CLEANUP_ARG).arg(temp_dir);
        _ = launch.spawn();
    }
    success
}

#[cfg_attr(not(windows), allow(dead_code))]
fn apply_portable(new_exe: &Path, target_exe: &Path, expected_hash: &str, temp_dir: &Path) -> bool {
    let Ok(mut locked) = open_locked_read(new_exe) else { return false };
    let ok_hash = sha256_file(&mut locked).is_ok_and(|hash| digests_equal(&hash, expected_hash));
    if !ok_hash {
        drop(locked);
        _ = fs::remove_file(new_exe);
        return false;
    }
    let Some(parent) = target_exe.parent() else { return false };
    let staged = parent.join(format!(".loquara-new-{}.exe", std::process::id()));
    let backup = parent.join(format!(".loquara-old-{}.exe", std::process::id()));
    let copied = locked.seek(SeekFrom::Start(0)).and_then(|_| {
        let mut out = fs::OpenOptions::new().create_new(true).write(true).open(&staged)?;
        io::copy(&mut locked, &mut out)?;
        out.sync_all()
    });
    drop(locked);
    _ = fs::remove_file(new_exe);
    if copied.is_err() {
        _ = fs::remove_file(&staged);
        relaunch_exe(target_exe, temp_dir);
        return false;
    }
    if fs::rename(target_exe, &backup).is_err() {
        _ = fs::remove_file(&staged);
        relaunch_exe(target_exe, temp_dir);
        return false;
    }
    if fs::rename(&staged, target_exe).is_err() {
        _ = fs::rename(&backup, target_exe);
        _ = fs::remove_file(&staged);
        relaunch_exe(target_exe, temp_dir);
        return false;
    }
    _ = fs::remove_file(&backup);
    relaunch_exe(target_exe, temp_dir);
    true
}

fn relaunch_exe(target_exe: &Path, temp_dir: &Path) {
    if target_exe.is_file() {
        _ = Command::new(target_exe).arg(CLEANUP_ARG).arg(temp_dir).spawn();
    }
}

fn apply_mac(staged: &Path, target_bundle: &Path, temp_dir: &Path) -> bool {
    let Some(parent) = target_bundle.parent() else { return false };
    let backup = parent.join(format!(".Loquara-old-{}.app", std::process::id()));
    if fs::rename(target_bundle, &backup).is_err() {
        _ = fs::remove_dir_all(staged);
        launch_mac_bundle(target_bundle);
        return false;
    }
    if fs::rename(staged, target_bundle).is_err() {
        _ = fs::rename(&backup, target_bundle);
        _ = fs::remove_dir_all(staged);
        launch_mac_bundle(target_bundle);
        return false;
    }
    _ = fs::remove_dir_all(&backup);
    if is_safe_temp_dir(temp_dir) {
        _ = fs::remove_dir_all(temp_dir);
    }
    launch_mac_bundle(target_bundle);
    true
}

fn launch_mac_bundle(bundle: &Path) {
    let opened = Command::new("open").arg("-n").arg(bundle).status().is_ok_and(|s| s.success());
    if !opened {
        _ = Command::new(bundle.join("Contents/MacOS/loquara")).spawn();
    }
}

/// Removes a previous updater temp folder passed via `--cleanup-update`, only if inside `std::env::temp_dir()`.
pub fn cleanup_from_args() {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == CLEANUP_ARG
            && let Some(dir) = args.next()
        {
            remove_safe_temp_dir(Path::new(&dir));
        }
    }
}

fn is_safe_temp_dir(dir: &Path) -> bool {
    let temp = std::env::temp_dir();
    let Some(name) = dir.file_name().and_then(|n| n.to_str()) else { return false };
    name.starts_with(TEMP_PREFIX) && dir.parent() == Some(temp.as_path())
}

fn remove_safe_temp_dir(dir: &Path) {
    if !is_safe_temp_dir(dir) {
        return;
    }
    // The helper may still be exiting on Windows, so try a few times quietly.
    std::thread::spawn({
        let dir = dir.to_path_buf();
        move || {
            for _ in 0..5 {
                if fs::remove_dir_all(&dir).is_ok() || !dir.exists() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(500));
            }
        }
    });
}

/// Returns false when the process is still running after the timeout.
#[cfg(windows)]
fn wait_for_exit(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows_sys::Win32::System::Threading::{OpenProcess, WaitForSingleObject};

    const SYNCHRONIZE: u32 = 0x0010_0000;
    let handle = unsafe { OpenProcess(SYNCHRONIZE, 0, pid) };
    if handle.is_null() {
        return true;
    }
    unsafe {
        let waited = WaitForSingleObject(handle, WAIT_EXIT_TIMEOUT.as_millis() as u32);
        CloseHandle(handle);
        waited == WAIT_OBJECT_0
    }
}

/// Returns false when the process is still running after the timeout.
#[cfg(unix)]
fn wait_for_exit(pid: u32) -> bool {
    unsafe extern "C" {
        fn kill(pid: i32, sig: i32) -> i32;
    }
    let Ok(pid) = i32::try_from(pid) else { return false };
    if pid <= 0 {
        return false;
    }
    let start = std::time::Instant::now();
    while start.elapsed() < WAIT_EXIT_TIMEOUT {
        if unsafe { kill(pid, 0) } != 0 {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

/// Opens the release page in the user's browser. Only accepts this repository's HTTPS release URLs.
pub fn open_page(url: &str) {
    let url = if is_allowed_release_page(url) { url } else { RELEASE_PAGE };
    #[cfg(windows)]
    {
        _ = Command::new("explorer.exe").arg(url).spawn();
    }
    #[cfg(target_os = "macos")]
    {
        _ = Command::new("open").arg(url).spawn();
    }
    #[cfg(target_os = "linux")]
    {
        _ = Command::new("xdg-open").arg(url).spawn();
    }
}

/// Reads the unix timestamp (seconds) of the last update check.
pub fn last_checked(folder: &Path) -> Option<u64> {
    fs::read_to_string(folder.join(CHECK_FILE)).ok()?.trim().parse().ok()
}

pub fn mark_checked(folder: &Path, now: u64) {
    _ = fs::write(folder.join(CHECK_FILE), now.to_string());
}

pub fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// How long to wait before the next automatic check.
pub fn next_check_delay(last: Option<u64>, now: u64) -> Duration {
    let Some(last) = last else { return FIRST_CHECK };
    if now < last {
        return FIRST_CHECK;
    }
    let elapsed = Duration::from_secs(now - last);
    if elapsed >= CHECK_EVERY { FIRST_CHECK } else { (CHECK_EVERY - elapsed).max(FIRST_CHECK) }
}

// Networking and URL validation.

fn fetch_bytes(
    url: &str,
    source: &Source,
    limit: u64,
    timeout: Duration,
    is_api: bool,
) -> Result<Vec<u8>, UpdateError> {
    let response = get_following_allowed(url, source, timeout, is_api)?;
    let mut reader = response.into_reader().take(limit + 1);
    let mut data = Vec::new();
    reader.read_to_end(&mut data).map_err(|e| UpdateError::Network(e.to_string()))?;
    if data.len() as u64 > limit {
        return Err(UpdateError::TooLarge);
    }
    Ok(data)
}

fn get_following_allowed(
    initial: &str,
    source: &Source,
    timeout: Duration,
    is_api: bool,
) -> Result<ureq::Response, UpdateError> {
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(20))
        .timeout(timeout)
        .redirects(0)
        .user_agent(&format!("Loquara/{}", env!("CARGO_PKG_VERSION")))
        .build();
    let mut current = initial.to_owned();
    for _ in 0..=MAX_REDIRECTS {
        let allowed =
            if is_api { is_allowed_api_url(&current, source) } else { is_allowed_asset_url(&current, source) };
        if !allowed {
            return Err(UpdateError::InvalidResponse("disallowed update address".to_owned()));
        }
        let mut req = agent.get(&current);
        if is_api {
            req = req.set("Accept", "application/vnd.github+json");
        }
        let response = req.call().map_err(|e| UpdateError::Network(e.to_string()))?;
        let status = response.status();
        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            let next = response
                .header("Location")
                .ok_or_else(|| UpdateError::InvalidResponse("redirect without location".to_owned()))?;
            current = next.to_owned();
            continue;
        }
        if status == 200 {
            return Ok(response);
        }
        return Err(UpdateError::Network(format!("unexpected status {status}")));
    }
    Err(UpdateError::InvalidResponse("too many redirects".to_owned()))
}

fn is_allowed_api_url(url: &str, source: &Source) -> bool {
    if !has_safe_url_chars(url) {
        return false;
    }
    #[cfg(feature = "rehearsal")]
    if let Some(base) = &source.local_base {
        return url == format!("{base}/repos/NikodemNowak/loquara/releases/latest");
    }
    let _ = source;
    url == API_LATEST
}

fn is_allowed_asset_url(url: &str, source: &Source) -> bool {
    if !has_safe_url_chars(url) {
        return false;
    }
    #[cfg(feature = "rehearsal")]
    if let Some(base) = &source.local_base {
        return url.starts_with(&format!("{base}{REPO_DOWNLOAD_PATH}"));
    }
    let _ = source;
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    // Reject userinfo tricks like github.com@evil.example and non-default ports.
    if authority.contains('@') || authority.contains(':') {
        return false;
    }
    if !ALLOWED_HOSTS.contains(&authority) {
        return false;
    }
    if authority == "github.com" {
        let full_path = format!("/{path}");
        let path_only = full_path.split(['?', '#']).next().unwrap_or("");
        return path_only.starts_with(REPO_DOWNLOAD_PATH) && !path_only.contains("..");
    }
    true
}

fn is_allowed_release_page(url: &str) -> bool {
    if url == RELEASE_PAGE {
        return true;
    }
    if !has_safe_url_chars(url) || url.contains(['?', '#']) || url.contains("..") {
        return false;
    }
    url.strip_prefix(TAG_PAGE_PREFIX).is_some_and(has_safe_tag_chars)
}

#[cfg(feature = "rehearsal")]
fn is_local_http_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("http://") else { return false };
    let host_port = rest.split('/').next().unwrap_or("");
    let host = if let Some(after) = host_port.strip_prefix('[') {
        let Some((ipv6, port_part)) = after.split_once(']') else { return false };
        if !port_part.is_empty() && !port_part.starts_with(':') {
            return false;
        }
        ipv6
    } else {
        host_port.split(':').next().unwrap_or("")
    };
    matches!(host, "127.0.0.1" | "::1" | "localhost")
}

fn has_safe_url_chars(url: &str) -> bool {
    !url.is_empty()
        && url.bytes().all(|b| {
            (0x21..=0x7e).contains(&b)
                && !matches!(b, b'"' | b'\'' | b'<' | b'>' | b'\\' | b'`' | b'{' | b'}' | b'|' | b'^')
        })
}

fn has_safe_tag_chars(tag: &str) -> bool {
    !tag.is_empty()
        && tag.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
        && !tag.contains("..")
}

fn is_safe_asset_name(name: &str) -> bool {
    !name.is_empty()
        && !name.contains("..")
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}

// Private temporary files.

fn create_private_temp_dir() -> io::Result<PathBuf> {
    let base = std::env::temp_dir();
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    for _ in 0..32 {
        let count = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = base.join(format!("{TEMP_PREFIX}{}-{nanos}-{count}", std::process::id()));
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut builder = DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        match builder.create(&dir) {
            Ok(()) => return Ok(dir),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    }
    Err(io::Error::new(io::ErrorKind::AlreadyExists, "could not create temporary folder"))
}

fn open_new_private(path: &Path) -> io::Result<File> {
    let mut options = fs::OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    #[cfg(windows)]
    std::os::windows::fs::OpenOptionsExt::share_mode(&mut options, 0);
    options.open(path)
}

fn open_locked_read(path: &Path) -> io::Result<File> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    std::os::windows::fs::OpenOptionsExt::share_mode(&mut options, FILE_SHARE_READ);
    options.open(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions_as_numbers() {
        let v = |s| Version::parse(s).unwrap();
        assert_eq!(v("0.15.0"), v("v0.15.0"));
        assert_eq!(v("0.15.0"), v("V0.15.0"));
        assert!(v("0.10.0") > v("0.9.9"));
        assert!(v("1.0.0") > v("0.99.99"));
        assert!(v("0.15.1") > v("0.15.0"));
        assert!(v("0.14.9") < v("0.15.0"));
        for bad in ["", "v", "0.15", "0.15.0.1", "0.15.0-rc1", "0.a.1", "vv1.0.0", "1. 2.3", "-1.0.0"] {
            assert_eq!(Version::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn parses_sha256sums_strictly() {
        let hash = "a".repeat(64);
        let other = "B".repeat(64);
        let sums = format!(
            "{hash}  Loquara-Windows-x64-setup.exe\r\n\
             {other} *Loquara-macOS-arm64.dmg\n\
             {}  ../evil.exe\n\
             short  Loquara-Windows-x64.exe\n",
            "c".repeat(64)
        );
        assert_eq!(find_checksum(&sums, "Loquara-Windows-x64-setup.exe"), Some(hash.clone()));
        assert_eq!(find_checksum(&sums, "Loquara-macOS-arm64.dmg"), Some("b".repeat(64)));
        assert_eq!(find_checksum(&sums, "Loquara-Windows-x64.exe"), None);
        assert_eq!(find_checksum(&sums, "../evil.exe"), None);
        let dup = format!("{hash}  Loquara-Windows-x64-setup.exe\n{other}  Loquara-Windows-x64-setup.exe\n");
        assert_eq!(find_checksum(&dup, "Loquara-Windows-x64-setup.exe"), None);
    }

    #[test]
    fn trusts_only_what_was_signed() {
        use ring::signature::{Ed25519KeyPair, KeyPair};
        let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
        let pair = Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap();
        let key = from_hex::<32>(&hex(pair.public_key().as_ref())).unwrap();
        let sums = b"abc  Loquara-macOS-arm64.dmg\n";
        let signature = hex(pair.sign(&[b"loquara release v1.2.3\n", &sums[..]].concat()).as_ref()) + "\n";
        assert!(is_signed(&key, "v1.2.3", sums, signature.as_bytes()));
        assert!(!is_signed(&key, "v1.2.4", sums, signature.as_bytes()), "another version");
        assert!(!is_signed(&key, "v1.2.3", b"abd  Loquara-macOS-arm64.dmg\n", signature.as_bytes()), "another file");
        assert!(!is_signed(&[1; 32], "v1.2.3", sums, signature.as_bytes()), "another key");
        for bad in ["", "00", &"0".repeat(128), &"zz".repeat(64)] {
            assert!(!is_signed(&key, "v1.2.3", sums, bad.as_bytes()), "{bad}");
        }
        assert!(RELEASE_KEY.trim().is_empty() || from_hex::<32>(RELEASE_KEY).is_some(), "the key in packaging");
    }

    #[test]
    fn decides_how_to_update() {
        let installed = Path::new(r"C:\Users\me\AppData\Local\Programs\Loquara");
        let exe = installed.join("Loquara.exe");
        assert_eq!(
            decide_windows(&exe, Some(installed), true, false),
            Action::WindowsSetup { install_dir: installed.to_path_buf() }
        );
        let upper = Path::new(r"c:\users\me\appdata\local\programs\loquara\loquara.exe");
        assert_eq!(
            decide_windows(upper, Some(installed), true, true),
            Action::WindowsSetup { install_dir: installed.to_path_buf() }
        );
        let portable = Path::new(r"D:\Tools\Loquara.exe");
        assert_eq!(
            decide_windows(portable, Some(installed), true, true),
            Action::WindowsPortable { exe: portable.to_path_buf() }
        );
        assert_eq!(decide_windows(portable, None, false, false), Action::OpenPage);

        let mac_exe = Path::new("/Applications/Loquara.app/Contents/MacOS/loquara");
        assert_eq!(find_app_bundle(mac_exe), Some(PathBuf::from("/Applications/Loquara.app")));
        assert_eq!(
            decide_macos(mac_exe, true),
            Action::MacDmg { app_bundle: PathBuf::from("/Applications/Loquara.app") }
        );
        assert_eq!(decide_macos(mac_exe, false), Action::OpenPage);
        assert_eq!(find_app_bundle(Path::new("/usr/local/bin/loquara")), None);
        assert_eq!(decide_macos(Path::new("/usr/local/bin/loquara"), true), Action::OpenPage);
    }

    #[test]
    fn checks_at_most_once_a_day() {
        assert_eq!(next_check_delay(None, 1_000_000), FIRST_CHECK);
        assert_eq!(next_check_delay(Some(2_000_000), 1_000_000), FIRST_CHECK);
        assert_eq!(next_check_delay(Some(1_000), 1_000 + CHECK_EVERY.as_secs()), FIRST_CHECK);
        assert_eq!(next_check_delay(Some(1_000), 1_000 + 60), CHECK_EVERY - Duration::from_secs(60));
        assert_eq!(next_check_delay(Some(1_000), 1_000 + CHECK_EVERY.as_secs() - 10), FIRST_CHECK);
    }

    #[test]
    fn validates_urls_strictly() {
        let github = Source::github();
        assert!(is_allowed_api_url(API_LATEST, &github));
        assert!(!is_allowed_api_url("http://api.github.com/repos/NikodemNowak/loquara/releases/latest", &github));
        assert!(!is_allowed_api_url("https://api.github.com/repos/other/loquara/releases/latest", &github));

        assert!(is_allowed_asset_url(
            "https://github.com/NikodemNowak/loquara/releases/download/v0.16.0/SHA256SUMS",
            &github
        ));
        assert!(is_allowed_asset_url(
            "https://objects.githubusercontent.com/github-production-release-asset/123?sig=abc",
            &github
        ));
        assert!(is_allowed_asset_url(
            "https://release-assets.githubusercontent.com/github-production-release-asset/123?sig=abc",
            &github
        ));
        assert!(!is_allowed_asset_url(
            "http://github.com/NikodemNowak/loquara/releases/download/v0.16.0/SHA256SUMS",
            &github
        ));
        assert!(!is_allowed_asset_url("https://github.com/other/loquara/releases/download/v0.16.0/a.exe", &github));
        assert!(!is_allowed_asset_url(
            "https://github.com@evil.example/NikodemNowak/loquara/releases/download/x",
            &github
        ));
        assert!(!is_allowed_asset_url("https://evil.example/Loquara.exe", &github));
        assert!(!is_allowed_asset_url(
            "https://github.com/NikodemNowak/loquara/releases/download/v0.16.0/../evil",
            &github
        ));

        assert!(is_allowed_release_page(RELEASE_PAGE));
        assert!(is_allowed_release_page("https://github.com/NikodemNowak/loquara/releases/tag/v0.16.0"));
        assert!(!is_allowed_release_page("https://evil.example/releases/tag/v0.16.0"));
        assert!(!is_allowed_release_page("https://github.com/NikodemNowak/loquara/releases/tag/v0.16.0?x=1"));
        assert!(!is_allowed_release_page("https://github.com/NikodemNowak/loquara/releases/tag/../other"));
    }

    #[cfg(feature = "rehearsal")]
    mod local_server {
        use std::io::BufRead;
        use std::net::TcpListener;
        use std::thread;

        use super::*;

        fn sha256_hex(data: &[u8]) -> String {
            Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect()
        }

        fn serve(routes: Vec<(String, String, Vec<u8>)>) -> (String, thread::JoinHandle<Vec<String>>) {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let base = format!("http://{}", listener.local_addr().unwrap());
            let handle = thread::spawn(move || {
                let mut agents = Vec::new();
                for _ in 0..routes.len() {
                    let Ok((mut stream, _)) = listener.accept() else { break };
                    let mut reader = io::BufReader::new(stream.try_clone().unwrap());
                    let mut first = String::new();
                    _ = reader.read_line(&mut first);
                    let path = first.split_whitespace().nth(1).unwrap_or("").to_owned();
                    let mut line = String::new();
                    loop {
                        line.clear();
                        if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
                            break;
                        }
                        if let Some((name, val)) = line.split_once(':')
                            && name.trim().eq_ignore_ascii_case("user-agent")
                        {
                            agents.push(val.trim().to_owned());
                        }
                    }
                    let found = routes.iter().find(|(p, _, _)| *p == path);
                    let head_and_body = match found {
                        Some((_, ct, body)) => (
                            format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                body.len()
                            ),
                            body.as_slice(),
                        ),
                        None => (
                            "HTTP/1.1 404 Not Found\r\nContent-Length: 9\r\nConnection: close\r\n\r\n".to_owned(),
                            &b"not found"[..],
                        ),
                    };
                    _ = stream.write_all(head_and_body.0.as_bytes()).and_then(|()| stream.write_all(head_and_body.1));
                }
                agents
            });
            (base, handle)
        }

        fn release_json(base: &str, tag: &str, asset: &str) -> Vec<u8> {
            format!(
                r#"{{"tag_name":"{tag}","draft":false,"prerelease":false,"assets":[
                    {{"name":"SHA256SUMS","browser_download_url":"{base}{REPO_DOWNLOAD_PATH}{tag}/SHA256SUMS"}},
                    {{"name":"{asset}","browser_download_url":"{base}{REPO_DOWNLOAD_PATH}{tag}/{asset}"}}
                ]}}"#
            )
            .into_bytes()
        }

        #[test]
        fn full_flow_downloads_and_verifies_from_local_server() {
            let asset = "Loquara-Windows-x64-setup.exe";
            let payload = b"fake-nsis-installer-content".to_vec();
            let hash = sha256_hex(&payload);
            let sums = format!("{hash}  {asset}\n").into_bytes();

            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let base = format!("http://{}", listener.local_addr().unwrap());
            let json = release_json(&base, "v99.0.0", asset);
            let routes = [
                ("/repos/NikodemNowak/loquara/releases/latest".to_owned(), "application/json".to_owned(), json),
                (format!("{REPO_DOWNLOAD_PATH}v99.0.0/SHA256SUMS"), "text/plain".to_owned(), sums),
                (
                    format!("{REPO_DOWNLOAD_PATH}v99.0.0/{asset}"),
                    "application/octet-stream".to_owned(),
                    payload.clone(),
                ),
            ];
            let server = thread::spawn(move || {
                let mut agents = Vec::new();
                for _ in 0..3 {
                    let (mut stream, _) = listener.accept().unwrap();
                    let mut reader = io::BufReader::new(stream.try_clone().unwrap());
                    let mut first = String::new();
                    _ = reader.read_line(&mut first);
                    let path = first.split_whitespace().nth(1).unwrap_or("").to_owned();
                    let mut line = String::new();
                    loop {
                        line.clear();
                        if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
                            break;
                        }
                        if let Some((name, val)) = line.split_once(':')
                            && name.trim().eq_ignore_ascii_case("user-agent")
                        {
                            agents.push(val.trim().to_owned());
                        }
                    }
                    let (_, ct, body) = routes.iter().find(|(p, _, _)| *p == path).unwrap();
                    let head = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    _ = stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(body));
                }
                agents
            });

            let source = Source::rehearsal(&base).unwrap();
            let available = check(&source, Version::parse("0.15.0").unwrap()).unwrap().unwrap();
            assert_eq!(available.version, Version::parse("99.0.0").unwrap());
            assert_eq!(available.page_url, "https://github.com/NikodemNowak/loquara/releases/tag/v99.0.0");

            let action = Action::WindowsSetup { install_dir: PathBuf::from(r"C:\Fake\Loquara") };
            let prepared = prepare_update(&source, &available, &action).unwrap();
            assert_eq!(prepared.sha256, hash);
            assert_eq!(fs::read(&prepared.file).unwrap(), payload);
            prepared.cleanup();
            let agents = server.join().unwrap();
            let expected_ua = format!("Loquara/{}", env!("CARGO_PKG_VERSION"));
            assert_eq!(agents, vec![expected_ua.clone(), expected_ua.clone(), expected_ua]);
        }

        #[test]
        fn rejects_downgrade_bad_checksum_and_disallowed_redirect() {
            let asset = "Loquara-Windows-x64-setup.exe";
            let (base, server) = serve(vec![(
                "/repos/NikodemNowak/loquara/releases/latest".to_owned(),
                "application/json".to_owned(),
                br#"{"tag_name":"v0.1.0","assets":[{"name":"SHA256SUMS","browser_download_url":"http://127.0.0.1/x"}]}"#
                    .to_vec(),
            )]);
            let source = Source::rehearsal(&base).unwrap();
            assert_eq!(check(&source, Version::parse("0.15.0").unwrap()).unwrap(), None);
            let _agents = server.join().unwrap();

            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let base = format!("http://{}", listener.local_addr().unwrap());
            let json = release_json(&base, "v99.0.0", asset);
            let bad_sums = format!("{}  {asset}\n", "0".repeat(64)).into_bytes();
            let routes = [
                ("/repos/NikodemNowak/loquara/releases/latest".to_owned(), "application/json".to_owned(), json),
                (format!("{REPO_DOWNLOAD_PATH}v99.0.0/SHA256SUMS"), "text/plain".to_owned(), bad_sums),
                (
                    format!("{REPO_DOWNLOAD_PATH}v99.0.0/{asset}"),
                    "application/octet-stream".to_owned(),
                    b"tampered".to_vec(),
                ),
            ];
            let server = thread::spawn(move || {
                for _ in 0..3 {
                    let (mut stream, _) = listener.accept().unwrap();
                    let mut line = String::new();
                    _ = io::BufReader::new(stream.try_clone().unwrap()).read_line(&mut line);
                    let path = line.split_whitespace().nth(1).unwrap_or("");
                    let (_, ct, body) = routes.iter().find(|(p, _, _)| p == path).unwrap();
                    let head = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    _ = stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(body));
                }
            });
            let source = Source::rehearsal(&base).unwrap();
            let available = check(&source, Version::parse("0.15.0").unwrap()).unwrap().unwrap();
            let action = Action::WindowsSetup { install_dir: PathBuf::from(r"C:\Fake\Loquara") };
            assert!(matches!(prepare_update(&source, &available, &action), Err(UpdateError::ChecksumMismatch)));
            server.join().unwrap();

            // Redirect to another host must be refused.
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let base = format!("http://{}", listener.local_addr().unwrap());
            let server = thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                let mut line = String::new();
                _ = io::BufReader::new(stream.try_clone().unwrap()).read_line(&mut line);
                let head = "HTTP/1.1 302 Found\r\nLocation: https://evil.example/payload\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                _ = stream.write_all(head.as_bytes());
            });
            let source = Source::rehearsal(&base).unwrap();
            assert!(matches!(check(&source, Version::parse("0.15.0").unwrap()), Err(UpdateError::InvalidResponse(_))));
            server.join().unwrap();
        }
    }
}
