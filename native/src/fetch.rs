//! Downloads speech models. A download that was interrupted goes on where it stopped, also after another start:
//! what came so far waits next to the model as `*.gz.part`. The folders are those of [`loquara_core::store`].

use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use flate2::read::GzDecoder;
use loquara_core::catalogue::{LANGUAGE_ID, ModelPack, PACKS, PARAGRAPHS, RemoteFile, VAD, find_pack};
use loquara_core::store::pack_files;
use sha2::{Digest, Sha256};

const BUFFER: usize = 64 * 1024;

#[cfg_attr(test, derive(Debug))]
pub enum Problem {
    /// No connection, or one that broke. What came so far is kept.
    Offline(String),
    DiskFull,
    /// Something else than the model came, twice.
    Broken,
    /// Nobody wants it any more.
    Stopped,
    /// The folder cannot be written to, for example.
    Storage(io::Error),
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Offline(reason) => write!(f, "no connection: {reason}"),
            Self::DiskFull => f.write_str("the disk is full"),
            Self::Broken => f.write_str("not the expected file"),
            Self::Stopped => f.write_str("not wanted any more"),
            Self::Storage(reason) => write!(f, "cannot be saved: {reason}"),
        }
    }
}

impl From<io::Error> for Problem {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Self::DiskFull,
            _ => Self::Storage(error),
        }
    }
}

/// A file that is not there yet.
pub struct Part {
    file: &'static RemoteFile,
    path: PathBuf,
}

impl Part {
    /// Bytes that still have to come.
    fn left(&self) -> u64 {
        self.file.gz_bytes.saturating_sub(size(&with_suffix(&self.path, ".gz.part")))
    }
}

/// What the packs still need. Files they share are there once.
pub fn missing<'a>(root: &Path, packs: impl IntoIterator<Item = &'a str>) -> Vec<Part> {
    let mut parts: Vec<Part> = Vec::new();
    for (file, path) in packs.into_iter().filter_map(find_pack).flat_map(|pack| wanted(root, pack)) {
        if !parts.iter().any(|part| part.path == path) && !is_ready(file, &path) {
            parts.push(Part { file, path });
        }
    }
    parts
}

/// Bytes to download altogether, and how many of them are still to come.
pub fn bytes(parts: &[Part]) -> (u64, u64) {
    (parts.iter().map(|part| part.file.gz_bytes).sum(), parts.iter().map(Part::left).sum())
}

/// Calls `goes_on` after every piece and stops when that says no.
pub fn download(root: &Path, pack: &str, mut goes_on: impl FnMut() -> bool) -> Result<(), Problem> {
    for part in missing(root, [pack]) {
        fetch(&address(part.file), part.file, &part.path, &mut goes_on)?;
    }
    Ok(())
}

/// Throws away what came of a pack that nobody wants any more.
pub fn forget(root: &Path, pack: &str) {
    if let Some(pack) = find_pack(pack) {
        _ = fs::remove_file(with_suffix(&pack_files(root, pack).model, ".gz.part"));
    }
}

/// Reads all models again and deletes those that were damaged on the disk, so that they can be downloaded anew.
pub fn remove_damaged(root: &Path) -> bool {
    let mut found = false;
    for (file, path) in PACKS.iter().flat_map(|pack| wanted(root, pack)) {
        if path.exists() && !sha256(&path).is_ok_and(|hash| hash == file.sha256) {
            _ = fs::remove_file(stamp(&path));
            found |= fs::remove_file(&path).is_ok();
        }
    }
    found
}

fn wanted(root: &Path, pack: &'static ModelPack) -> [(&'static RemoteFile, PathBuf); 4] {
    let files = pack_files(root, pack);
    [(&pack.model, files.model), (&VAD, files.vad), (&LANGUAGE_ID, files.language_id), (&PARAGRAPHS, files.paragraphs)]
}

fn address(file: &RemoteFile) -> String {
    let address = file.url();
    #[cfg(feature = "rehearsal")]
    if let (Ok(mirror), Some((_, name))) = (std::env::var("LOQUARA_MIRROR"), address.split_once("/models/")) {
        return format!("{mirror}/{name}");
    }
    address
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}

/// The same as in the core: whoever has it was checked.
fn stamp(path: &Path) -> PathBuf {
    with_suffix(path, ".verified")
}

fn size(path: &Path) -> u64 {
    fs::metadata(path).map_or(0, |data| data.len())
}

fn is_ready(file: &RemoteFile, path: &Path) -> bool {
    if size(path) != file.raw_bytes {
        return false;
    }
    if fs::read_to_string(stamp(path)).is_ok_and(|hash| hash == file.sha256) {
        return true;
    }
    let is_right = sha256(path).is_ok_and(|hash| hash == file.sha256);
    if is_right {
        _ = fs::write(stamp(path), file.sha256);
    }
    is_right
}

fn hex(hasher: Sha256) -> String {
    hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect()
}

fn sha256(path: &Path) -> io::Result<String> {
    let mut hasher = Sha256::new();
    io::copy(&mut File::open(path)?, &mut hasher)?;
    Ok(hex(hasher))
}

fn fetch(address: &str, file: &RemoteFile, path: &Path, goes_on: &mut impl FnMut() -> bool) -> Result<(), Problem> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let packed = with_suffix(path, ".gz.part");
    for _ in 0..2 {
        receive(address, file, &packed, goes_on)?;
        let is_right = unpack(file, &packed, path)?;
        fs::remove_file(&packed)?;
        if is_right {
            return Ok(());
        }
        // Once more from the beginning, as something else may have been in between.
    }
    Err(Problem::Broken)
}

/// Adds to `packed` what is missing at its end.
fn receive(address: &str, file: &RemoteFile, packed: &Path, goes_on: &mut impl FnMut() -> bool) -> Result<(), Problem> {
    let have = size(packed);
    if have == file.gz_bytes {
        return Ok(());
    }
    // Longer than it can be.
    let have = if have > file.gz_bytes { 0 } else { have };
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(20))
        .build();
    let mut request = agent.get(address);
    if have > 0 {
        request = request.set("Range", &format!("bytes={have}-"));
    }
    let response = request.call().map_err(|e| Problem::Offline(e.to_string()))?;
    let is_rest = response.status() == 206
        && response.header("Content-Range").is_some_and(|range| range.starts_with(&format!("bytes {have}-")));
    let mut out = if is_rest { File::options().append(true).open(packed)? } else { File::create(packed)? };
    // One byte too many is enough to notice.
    let mut left = file.gz_bytes + 1 - if is_rest { have } else { 0 };
    let mut source = response.into_reader().take(left);
    let mut buffer = vec![0; BUFFER];
    let mut broke = "the connection broke".to_owned();
    while left > 0 {
        let count = match source.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => count,
            Err(reason) => {
                broke = reason.to_string();
                break;
            }
        };
        out.write_all(buffer.get(..count).unwrap_or_default())?;
        left -= count as u64;
        if !goes_on() {
            return Err(Problem::Stopped);
        }
    }
    drop(out);
    if left <= 1 {
        return Ok(());
    }
    // The page of a hotel that wants a password is no part of the file.
    if !starts_like_gzip(packed) {
        fs::remove_file(packed)?;
    }
    Err(Problem::Offline(broke))
}

fn starts_like_gzip(path: &Path) -> bool {
    let mut start = [0; 2];
    File::open(path).and_then(|mut file| file.read_exact(&mut start)).is_ok() && start == [0x1f, 0x8b]
}

/// False when it is not the expected file.
fn unpack(file: &RemoteFile, packed: &Path, path: &Path) -> Result<bool, Problem> {
    let unpacked = with_suffix(path, ".part");
    let result = unpack_to(file, packed, &unpacked);
    if !matches!(result, Ok(true)) {
        _ = fs::remove_file(&unpacked);
        return result;
    }
    fs::rename(&unpacked, path)?;
    fs::write(stamp(path), file.sha256)?;
    Ok(true)
}

fn unpack_to(file: &RemoteFile, packed: &Path, unpacked: &Path) -> Result<bool, Problem> {
    let mut source = GzDecoder::new(File::open(packed)?).take(file.raw_bytes + 1);
    let mut out = File::create(unpacked)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; BUFFER];
    loop {
        match source.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => {
                let bytes = buffer.get(..count).unwrap_or_default();
                hasher.update(bytes);
                out.write_all(bytes)?;
            }
            Err(_) => return Ok(false),
        }
    }
    out.sync_all()?;
    Ok(hex(hasher) == file.sha256)
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    use flate2::{Compression, write::GzEncoder};

    use super::*;

    /// How the server answers one request.
    enum Answer {
        /// Only that many bytes of what was asked for, then the connection breaks.
        Cut(usize),
        Whole,
        /// Does not know how to go on somewhere.
        NoRanges,
        Damaged,
        Page,
        Busy,
    }

    struct Case {
        address: String,
        file: RemoteFile,
        path: PathBuf,
        content: Vec<u8>,
        /// Where each request wanted to go on.
        asked: Arc<Mutex<Vec<Option<usize>>>>,
    }

    fn case(name: &str, answers: Vec<Answer>) -> Case {
        let mut state = 7_u32;
        let content: Vec<u8> = (0..300_000)
            .map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (state >> 24) as u8
            })
            .collect();
        let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(&content).unwrap();
        let whole = encoder.finish().unwrap();
        let mut hasher = Sha256::new();
        hasher.update(&content);
        let (gz_bytes, raw_bytes) = (whole.len() as u64, content.len() as u64);
        let file = RemoteFile { remote: "test.gz", gz_bytes, raw_bytes, sha256: hex(hasher).leak() };
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/test.gz", listener.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let log = asked.clone();
        std::thread::spawn(move || {
            for answer in answers {
                let (mut stream, _) = listener.accept().unwrap();
                let mut from = None;
                for line in BufReader::new(stream.try_clone().unwrap()).lines() {
                    let line = line.unwrap().to_lowercase();
                    if let Some(range) = line.strip_prefix("range: bytes=") {
                        from = range.trim_end_matches('-').parse().ok();
                    }
                    if line.is_empty() {
                        break;
                    }
                }
                log.lock().unwrap().push(from);
                let rest = &whole[from.unwrap_or(0)..];
                let mut damaged = whole.clone();
                damaged[150_000] ^= 1;
                let (body, length) = match answer {
                    Answer::Cut(count) => (&rest[..count], rest.len()),
                    Answer::Whole => (rest, rest.len()),
                    Answer::NoRanges => (&whole[..], whole.len()),
                    Answer::Damaged => (&damaged[..], damaged.len()),
                    Answer::Page | Answer::Busy => (&b"<html>Log in</html>"[..], 19),
                };
                let status = match (answer, from) {
                    (Answer::Busy, _) => "503 Busy".to_owned(),
                    (Answer::Cut(_) | Answer::Whole, Some(from)) => {
                        let (last, all) = (whole.len() - 1, whole.len());
                        format!("206 Partial Content\r\nContent-Range: bytes {from}-{last}/{all}")
                    }
                    _ => "200 OK".to_owned(),
                };
                let head = format!("HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n");
                _ = stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(body));
            }
        });
        let folder = std::env::temp_dir().join(format!("loquara-fetch-{name}-{}", std::process::id()));
        _ = fs::remove_dir_all(&folder);
        Case { address, file, path: folder.join("pack/model.tzf"), content, asked }
    }

    impl Case {
        fn fetch(&self) -> Result<(), Problem> {
            fetch(&self.address, &self.file, &self.path, &mut || true)
        }

        fn kept(&self) -> u64 {
            size(&with_suffix(&self.path, ".gz.part"))
        }

        fn arrived(&self) {
            assert_eq!(fs::read(&self.path).unwrap(), self.content);
            assert!(is_ready(&self.file, &self.path));
            assert!(!with_suffix(&self.path, ".gz.part").exists() && !with_suffix(&self.path, ".part").exists());
        }
    }

    #[test]
    fn goes_on_where_the_connection_broke() {
        let case = case("resume", vec![Answer::Cut(100_000), Answer::Busy, Answer::Cut(50_000), Answer::Whole]);
        for kept in [100_000, 100_000, 150_000] {
            assert!(matches!(case.fetch(), Err(Problem::Offline(_))));
            assert_eq!(case.kept(), kept);
            assert!(!case.path.exists());
        }
        case.fetch().unwrap();
        case.arrived();
        assert_eq!(*case.asked.lock().unwrap(), [None, Some(100_000), Some(100_000), Some(150_000)]);
    }

    #[test]
    fn begins_again_when_the_server_cannot_go_on() {
        let case = case("no-ranges", vec![Answer::Cut(100_000), Answer::NoRanges]);
        assert!(case.fetch().is_err());
        case.fetch().unwrap();
        case.arrived();
    }

    #[test]
    fn a_damaged_download_is_repeated_once() {
        let once = case("damaged", vec![Answer::Damaged, Answer::Whole]);
        once.fetch().unwrap();
        once.arrived();
        let always = case("always-damaged", vec![Answer::Damaged, Answer::Damaged]);
        assert!(matches!(always.fetch(), Err(Problem::Broken)));
        assert!(!always.path.exists());
        assert_eq!(always.kept(), 0);
    }

    #[test]
    fn the_page_of_a_hotel_is_not_a_model() {
        let case = case("hotel", vec![Answer::Page, Answer::Whole]);
        assert!(matches!(case.fetch(), Err(Problem::Offline(_))));
        case.fetch().unwrap();
        case.arrived();
        assert_eq!(*case.asked.lock().unwrap(), [None, None]);
    }

    #[test]
    fn stops_and_goes_on_later() {
        let case = case("stop", vec![Answer::Whole, Answer::Whole]);
        let stopped = fetch(&case.address, &case.file, &case.path, &mut || false);
        assert!(matches!(stopped, Err(Problem::Stopped)));
        assert!(case.kept() > 0);
        case.fetch().unwrap();
        case.arrived();
    }

    #[test]
    fn tells_a_full_disk_from_other_trouble() {
        // What the systems really say.
        let code = if cfg!(windows) { 112 } else { 28 };
        assert!(matches!(io::Error::from_raw_os_error(code).into(), Problem::DiskFull));
        assert!(matches!(io::Error::from(io::ErrorKind::PermissionDenied).into(), Problem::Storage(_)));
    }

    #[test]
    fn counts_shared_files_once() {
        let nowhere = std::env::temp_dir().join("loquara-no-models");
        let (one, left) = bytes(&missing(&nowhere, ["pl-cs-sk"]));
        assert_eq!(one, left);
        let (both, _) = bytes(&missing(&nowhere, ["pl-cs-sk", "en-es-it-pt"]));
        assert_eq!(both, one + find_pack("en-es-it-pt").unwrap().model.gz_bytes);
        assert!(one > VAD.gz_bytes + LANGUAGE_ID.gz_bytes + PARAGRAPHS.gz_bytes);
    }
}
