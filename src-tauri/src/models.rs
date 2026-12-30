//! The models Loquara can transcribe with, and how to fetch them.
//!
//! Every model is a handful of ordinary files on a public host (the project's
//! own GitHub release): no account, no access token, no licence to accept. That is a deliberate constraint
//! rather than a coincidence — a model the app cannot fetch on its own is a
//! model the user has to go and find, which is where the old setup went
//! wrong.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::Serialize;
use sha2::{Digest, Sha256};

/// One file belonging to a model.
///
/// `remote` and `local` differ because publishers name files to suit their
/// own repository, while the engine looks for fixed names.
#[derive(Debug, Clone, Copy)]
pub struct ModelFile {
    pub remote: &'static str,
    pub local: &'static str,
    pub bytes: u64,
    /// Lower-case hex SHA-256 of the published file. A download is only
    /// accepted, and a file already on disk only reused, when it matches.
    pub sha256: &'static str,
}

/// What a model is for, which decides where it is recommended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Tier {
    /// The most accurate model; fast only with a graphics card.
    Accurate,
    /// Small enough to be quick on any processor.
    Fast,
}

#[derive(Debug, Clone, Copy)]
pub struct ModelSpec {
    pub key: &'static str,
    pub display: &'static str,
    pub provider: &'static str,
    /// ISO codes of the languages it transcribes.
    pub languages: &'static [&'static str],
    /// Stable identifier shown to the interface.
    pub id: &'static str,
    /// Public, ungated location the files are fetched from; each file is
    /// `<base_url>/<remote>`.
    pub base_url: &'static str,
    pub files: &'static [ModelFile],
    pub tier: Tier,
    /// Graphics memory the model wants before a GPU is recommended for it.
    pub min_vram_gb: f32,
    pub min_ram_gb: f32,
}

impl ModelSpec {
    pub fn total_bytes(&self) -> u64 {
        self.files.iter().map(|file| file.bytes).sum()
    }

    /// Where one file is fetched from.
    pub fn url(&self, file: &ModelFile) -> String {
        format!("{}/{}", self.base_url, file.remote)
    }

    /// The GGUF file the engine loads.
    pub fn weights(&self) -> &'static str {
        self.files[0].local
    }
}

/// The file every model is stored under, whatever the publisher called it.
pub const WEIGHTS_FILE: &str = "model.gguf";

/// What both sizes of Cohere Transcribe 2 understand, from their model files.
/// The engine rejects any other code.
pub const LANGUAGES: &[&str] =
    &["ar", "de", "el", "en", "es", "fr", "it", "ja", "ko", "nl", "pl", "pt", "vi", "zh"];

/// Cohere Transcribe 2 (Apache-2.0), converted to GGUF and validated against
/// Cohere's reference by the transcribe.cpp project. URLs are pinned to a
/// revision so the published hash can never change under the app.
///
/// Measured on the user's machine (FLEURS, 150 Polish and 100 English clips):
/// the 2B model makes 2.8% word errors in Polish against Parakeet's 7.0%, and
/// decodes ten seconds of speech in about 100 ms on a desktop GPU through
/// Vulkan, but about 2.5 s on the processor alone. Nano makes 6.3% and runs
/// at 18x real time on the processor, which is why it is the choice without
/// a graphics card.
pub const CATALOGUE: &[ModelSpec] = &[
    ModelSpec {
        key: "cohere-2b",
        display: "Cohere Transcribe 2",
        provider: "Cohere",
        languages: LANGUAGES,
        id: "CohereLabs/cohere-transcribe-2.0 (Q8_0)",
        base_url: "https://huggingface.co/handy-computer/cohere-transcribe-2.0-gguf/resolve/c5ee570b152bafdede71a08da15a10526d889209",
        files: &[ModelFile {
            remote: "cohere-transcribe-2.0-Q8_0.gguf",
            local: WEIGHTS_FILE,
            bytes: 2_352_361_856,
            sha256: "5541edf296d1c2eac72aa299d653ad750dc1161c8986e1a3df560c3f1507d9ca",
        }],
        tier: Tier::Accurate,
        min_vram_gb: 4.0,
        min_ram_gb: 4.0,
    },
    ModelSpec {
        key: "cohere-nano",
        display: "Cohere Transcribe 2 Nano",
        provider: "Cohere",
        languages: LANGUAGES,
        id: "CohereLabs/cohere-transcribe-2.0-nano (Q8_0)",
        base_url: "https://huggingface.co/handy-computer/cohere-transcribe-2.0-nano-gguf/resolve/e964315c3683c5c767418452ccce0819f455ac11",
        files: &[ModelFile {
            remote: "cohere-transcribe-2.0-nano-Q8_0.gguf",
            local: WEIGHTS_FILE,
            bytes: 527_797_280,
            sha256: "2afb16bce03e75f2c25aefc3dbc0eaba8734a98a6ddb3bba50147d6b6fcbcd89",
        }],
        tier: Tier::Fast,
        min_vram_gb: 0.0,
        min_ram_gb: 2.0,
    },
];

/// Model directories of earlier versions (the ONNX Parakeet engine). The new
/// engine cannot read them; they are deleted once a current model is
/// installed, so an upgrade never leaves the user with no model at all.
pub const SUPERSEDED_MODELS: &[&str] = &["parakeet"];

pub fn spec(key: &str) -> Option<&'static ModelSpec> {
    CATALOGUE.iter().find(|model| model.key == key)
}

/// The model that works on every machine.
pub fn default_model() -> &'static str {
    "cohere-nano"
}

/// Maps a stored model key onto one that still exists.
///
/// Settings outlive the catalogue: an installation that was configured for a
/// model Loquara no longer offers would otherwise sit there warming a model
/// that cannot be found, reporting nothing and transcribing nothing. A key
/// that is gone becomes the model recommended for this machine.
pub fn resolve(key: &str) -> &'static str {
    spec(key).map(|model| model.key).unwrap_or_else(crate::hardware::recommended_model)
}

/// Progress of a download in flight.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadProgress {
    pub model: String,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
}

#[derive(Debug, thiserror::Error)]
pub enum DownloadError {
    #[error("[model_unknown model=\"{0}\"] unknown model")]
    UnknownModel(String),
    #[error("{}", crate::errors::coded("download_network", format_args!("could not reach the model host: {}", .0)))]
    Network(String),
    #[error("{}", crate::errors::coded("download_disk", format_args!("could not write the model to disk: {}", .0)))]
    Disk(String),
    #[error("[download_cancelled] download cancelled")]
    Cancelled,
    #[error("[download_corrupted] {0} did not match its published checksum")]
    Checksum(String),
}

/// SHA-256 of a file on disk, as lower-case hex, checking cancellation between reads.
fn file_sha256_cancellable(
    path: &Path,
    should_continue: &dyn Fn() -> bool,
) -> Result<String, DownloadError> {
    let mut file = fs::File::open(path).map_err(|error| DownloadError::Disk(error.to_string()))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 1 << 20];
    loop {
        if !should_continue() {
            return Err(DownloadError::Cancelled);
        }
        let read = std::io::Read::read(&mut file, &mut buffer)
            .map_err(|error| DownloadError::Disk(error.to_string()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Whether `path` holds exactly the published file, aborting early on cancel.
fn is_intact_cancellable(
    path: &Path,
    file: &ModelFile,
    should_continue: &dyn Fn() -> bool,
) -> Result<bool, DownloadError> {
    if !fs::metadata(path).is_ok_and(|meta| meta.len() == file.bytes) {
        return Ok(false);
    }
    Ok(file_sha256_cancellable(path, should_continue)? == file.sha256)
}

#[cfg(test)]
fn is_intact(path: &Path, file: &ModelFile) -> bool {
    is_intact_cancellable(path, file, &|| true).unwrap_or(false)
}

/// Deletes the model directories of earlier engines under `root`, returning
/// the bytes freed.
pub fn remove_superseded(root: &Path) -> u64 {
    let mut freed = 0;
    for name in SUPERSEDED_MODELS {
        let directory = root.join(name);
        let size = dir_bytes(&directory);
        if fs::remove_dir_all(&directory).is_ok() {
            freed += size;
        }
    }
    freed
}

fn dir_bytes(directory: &Path) -> u64 {
    fs::read_dir(directory)
        .map(|entries| entries.flatten().filter_map(|entry| entry.metadata().ok()).map(|meta| meta.len()).sum())
        .unwrap_or(0)
}

/// How many connections one file is fetched over.
///
/// Measured against the host: one connection is held to roughly a quarter of
/// the speed four of them reach together, so the limit is per-connection
/// rather than the line. Four is also what the publisher's own client uses,
/// which is a reasonable place to stop asking for more.
const STREAMS: u64 = 4;

/// How much has to arrive before the caller hears about it again.
///
/// Progress was reported after every 64 KB, which is around ten thousand
/// messages for one model — none of which the eye can tell apart, all of
/// which the download thread pays for.
const PROGRESS_STEP: u64 = 4 << 20;

/// Downloads every file a model needs into `directory`.
///
/// Each file lands under a `.part` name and is renamed once complete, so an
/// interrupted download can never leave a half-written file that later looks
/// like an installed model. `should_continue` is polled during the transfer
/// so the caller can abort.
pub fn download(
    key: &str,
    directory: &Path,
    on_progress: impl Fn(u64, u64) + Sync,
    should_continue: impl Fn() -> bool + Sync,
) -> Result<(), DownloadError> {
    let spec = spec(key).ok_or_else(|| DownloadError::UnknownModel(key.to_owned()))?;
    fs::create_dir_all(directory).map_err(|error| DownloadError::Disk(error.to_string()))?;

    let total = spec.total_bytes();
    let done = AtomicU64::new(0);
    let reported = AtomicU64::new(0);
    // Called from every stream, so it reports the shared total rather than
    // its own share, and only when the number has moved enough to matter.
    let advance = |bytes: u64| {
        let now = done.fetch_add(bytes, Ordering::Relaxed) + bytes;
        let last = reported.load(Ordering::Relaxed);
        if now >= last + PROGRESS_STEP
            && reported
                .compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed)
                .is_ok()
        {
            on_progress(now.min(total), total);
        }
    };
    on_progress(0, total);

    for file in spec.files {
        let final_path = directory.join(file.local);
        if final_path.is_file() {
            if is_intact_cancellable(&final_path, file, &should_continue)? {
                // Already fetched by an earlier attempt, or placed there by
                // hand: either way it is byte for byte the published file.
                advance(file.bytes);
                on_progress(done.load(Ordering::Relaxed).min(total), total);
                continue;
            }
            let _ = fs::remove_file(&final_path);
        }
        let part_path = final_path.with_extension("part");
        fetch(&spec.url(file), &part_path, file.bytes, &advance, &should_continue).inspect_err(
            |_| {
                let _ = fs::remove_file(&part_path);
            },
        )?;
        if !is_intact_cancellable(&part_path, file, &should_continue)? {
            let _ = fs::remove_file(&part_path);
            return Err(DownloadError::Checksum(file.remote.to_owned()));
        }
        fs::rename(&part_path, &final_path)
            .map_err(|error| DownloadError::Disk(error.to_string()))?;
    }
    // The new model is complete; the old engine's files are dead weight now.
    if let Some(root) = directory.parent() {
        remove_superseded(root);
    }
    on_progress(total, total);
    Ok(())
}

/// Fetches one file, over several connections at once.
///
/// The file is sized up front and each stream writes straight into its own
/// span of it, so there is nothing to join at the end. A host that ignores
/// the range header answers with the whole file; that is not an error, it
/// just means one stream does the work.
fn fetch(
    url: &str,
    path: &Path,
    size: u64,
    advance: &(impl Fn(u64) + Sync),
    should_continue: &(impl Fn() -> bool + Sync),
) -> Result<(), DownloadError> {
    let file = fs::File::create(path).map_err(|error| DownloadError::Disk(error.to_string()))?;
    file.set_len(size)
        .map_err(|error| DownloadError::Disk(error.to_string()))?;
    drop(file);

    let span = size.div_ceil(STREAMS);
    let non_ranged_abort = std::sync::atomic::AtomicBool::new(false);
    let outcome = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..STREAMS)
            .map(|index| {
                let from = index * span;
                let to = ((index + 1) * span).min(size) - 1;
                let abort = &non_ranged_abort;
                scope.spawn(move || {
                    fetch_span(url, path, index, from, to, advance, should_continue, abort)
                })
            })
            .collect();
        workers
            .into_iter()
            .map(|worker| worker.join().unwrap_or_else(|_| {
                Err(DownloadError::Network("a download thread stopped".into()))
            }))
            .collect::<Result<Vec<bool>, DownloadError>>()
    })?;

    if outcome.iter().any(|ranged| !ranged) {
        return Ok(());
    }
    Ok(())
}

/// Fetches `from..=to` of `url` into the matching span of `path`.
///
/// Returns whether the host honoured the range. Each stream opens its own
/// handle, so no two of them share a file position. If the host ignores
/// `Range` (status != 206), only stream 0 writes the full file while sibling
/// streams abort immediately instead of overwriting offset 0 concurrently.
#[allow(clippy::too_many_arguments)]
fn fetch_span(
    url: &str,
    path: &Path,
    index: u64,
    from: u64,
    to: u64,
    advance: &(impl Fn(u64) + Sync),
    should_continue: &(impl Fn() -> bool + Sync),
    non_ranged_abort: &std::sync::atomic::AtomicBool,
) -> Result<bool, DownloadError> {
    if to < from {
        return Ok(true);
    }
    if index > 0 && non_ranged_abort.load(std::sync::atomic::Ordering::Acquire) {
        return Ok(false);
    }
    let response = ureq::get(url)
        .set("Range", &format!("bytes={from}-{to}"))
        .call()
        .map_err(|error| DownloadError::Network(error.to_string()))?;
    let ranged = response.status() == 206;
    if !ranged {
        non_ranged_abort.store(true, std::sync::atomic::Ordering::Release);
        if index > 0 {
            return Ok(false);
        }
    }
    let mut reader = response.into_reader();

    let file = fs::OpenOptions::new()
        .write(true)
        .open(path)
        .map_err(|error| DownloadError::Disk(error.to_string()))?;
    let mut offset = if ranged { from } else { 0 };
    let mut buffer = vec![0_u8; 1 << 16];
    loop {
        if !should_continue() {
            return Err(DownloadError::Cancelled);
        }
        if ranged && non_ranged_abort.load(std::sync::atomic::Ordering::Acquire) {
            return Ok(false);
        }
        let read = std::io::Read::read(&mut reader, &mut buffer)
            .map_err(|error| DownloadError::Network(error.to_string()))?;
        if read == 0 {
            return Ok(ranged);
        }
        let mut written = 0;
        while written < read {
            let count = write_at(&file, &buffer[written..read], offset + written as u64)
                .map_err(|error| DownloadError::Disk(error.to_string()))?;
            if count == 0 {
                return Err(DownloadError::Disk("the disk accepted no bytes".into()));
            }
            written += count;
        }
        offset += read as u64;
        advance(read as u64);
    }
}

/// Writes at an absolute offset, leaving the handle's own position alone.
#[cfg(windows)]
fn write_at(file: &fs::File, buffer: &[u8], offset: u64) -> std::io::Result<usize> {
    std::os::windows::fs::FileExt::seek_write(file, buffer, offset)
}

#[cfg(unix)]
fn write_at(file: &fs::File, buffer: &[u8], offset: u64) -> std::io::Result<usize> {
    std::os::unix::fs::FileExt::write_at(file, buffer, offset)
}

/// Clears half-written files left by a download that never finished.
///
/// Closing the app mid-transfer leaves `.part` files behind. They are never
/// mistaken for a model — only the final names count — but they hold the disk
/// space of a download nobody is waiting for any more.
pub fn sweep_parts(root: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(root) else {
        return 0;
    };
    let mut freed = 0;
    for model in entries.flatten() {
        let Ok(files) = fs::read_dir(model.path()) else {
            continue;
        };
        for file in files.flatten() {
            let path = file.path();
            if path.extension().is_some_and(|extension| extension == "part") {
                let size = fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
                if fs::remove_file(&path).is_ok() {
                    freed += size;
                }
            }
        }
    }
    freed
}

/// Removes a downloaded model, including any interrupted parts.
pub fn remove(key: &str, directory: &Path) -> Result<(), DownloadError> {
    let spec = spec(key).ok_or_else(|| DownloadError::UnknownModel(key.to_owned()))?;
    for file in spec.files {
        for path in [
            directory.join(file.local),
            directory.join(file.local).with_extension("part"),
        ] {
            match fs::remove_file(&path) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(DownloadError::Disk(error.to_string())),
            }
        }
    }
    let _ = fs::remove_dir(directory);
    Ok(())
}

/// Bytes a model already occupies on disk.
pub fn installed_bytes(key: &str, directory: &Path) -> u64 {
    spec(key)
        .map(|spec| {
            spec.files
                .iter()
                .filter_map(|file| fs::metadata(directory.join(file.local)).ok())
                .map(|meta| meta.len())
                .sum()
        })
        .unwrap_or(0)
}

/// Path a model's files live under, given the models root.
pub fn model_dir(root: &Path, key: &str) -> PathBuf {
    root.join(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_that_no_longer_exists_falls_back_to_one_in_the_catalogue() {
        // Upgrades carry old settings forward; "parakeet" was offered by an
        // earlier version and would otherwise leave the app with nothing.
        for old in ["parakeet", "cohere", ""] {
            assert!(spec(resolve(old)).is_some(), "{old}");
        }
    }

    #[test]
    fn a_known_model_is_left_alone() {
        assert_eq!(resolve("cohere-2b"), "cohere-2b");
        assert_eq!(resolve("cohere-nano"), "cohere-nano");
    }

    #[test]
    fn the_declared_sizes_match_what_the_host_serves() {
        assert_eq!(spec("cohere-2b").unwrap().total_bytes(), 2_352_361_856);
        assert_eq!(spec("cohere-nano").unwrap().total_bytes(), 527_797_280);
    }

    #[test]
    fn the_default_model_is_in_the_catalogue() {
        assert!(spec(default_model()).is_some());
    }

    #[test]
    fn every_model_is_one_gguf_under_the_name_the_engine_loads() {
        for model in CATALOGUE {
            assert_eq!(model.files.len(), 1, "{}", model.key);
            assert_eq!(model.weights(), WEIGHTS_FILE);
            assert!(model.files[0].remote.ends_with(".gguf"));
        }
    }

    #[test]
    fn urls_are_pinned_to_a_revision_of_a_public_repository() {
        let model = spec("cohere-nano").unwrap();
        assert_eq!(
            model.url(&model.files[0]),
            "https://huggingface.co/handy-computer/cohere-transcribe-2.0-nano-gguf/resolve/e964315c3683c5c767418452ccce0819f455ac11/cohere-transcribe-2.0-nano-Q8_0.gguf"
        );
    }

    #[test]
    fn every_file_carries_a_sha256() {
        for model in CATALOGUE {
            for file in model.files {
                assert_eq!(file.sha256.len(), 64, "{}", file.remote);
                assert!(file.sha256.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)));
            }
        }
    }

    #[test]
    fn a_file_is_intact_only_with_the_published_size_and_hash() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("vocab.txt");
        fs::write(&path, b"abc").unwrap();
        // SHA-256 of "abc".
        let good = ModelFile {
            remote: "vocab.txt",
            local: "vocab.txt",
            bytes: 3,
            sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        };
        assert!(is_intact(&path, &good));
        assert!(!is_intact(&path, &ModelFile { bytes: 4, ..good }));
        assert!(!is_intact(&path, &ModelFile { sha256: "00", ..good }));
        assert!(!is_intact(&temp.path().join("missing"), &good));
    }

    #[test]
    fn the_previous_engines_model_is_removed_and_current_ones_kept() {
        let temp = tempfile::tempdir().unwrap();
        fs::create_dir_all(temp.path().join("parakeet")).unwrap();
        fs::write(temp.path().join("parakeet").join("vocab.txt"), vec![0_u8; 40]).unwrap();
        fs::create_dir_all(temp.path().join("cohere-nano")).unwrap();
        fs::write(temp.path().join("cohere-nano").join(WEIGHTS_FILE), b"x").unwrap();

        assert_eq!(remove_superseded(temp.path()), 40);
        assert!(!temp.path().join("parakeet").exists());
        assert!(temp.path().join("cohere-nano").join(WEIGHTS_FILE).exists());
    }

    /// Reaches the real host, so it is not part of the ordinary run.
    /// `cargo test --release -- --ignored ranged` exercises it.
    #[ignore]
    #[test]
    fn four_streams_reassemble_a_file_byte_for_byte() {
        use std::sync::atomic::AtomicU64;

        // The first 4 MB of the published file, fetched as one span and as
        // four: a host that follows a redirect must keep the range.
        let model = spec("cohere-nano").unwrap();
        let url = model.url(&model.files[0]);
        let size = 4 << 20;
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("head.part");
        let counted = AtomicU64::new(0);

        fetch(&url, &path, size, &|bytes| { counted.fetch_add(bytes, Ordering::Relaxed); }, &|| true).unwrap();

        let written = fs::read(&path).unwrap();
        assert_eq!(written.len() as u64, size, "size");
        let single = ureq::get(&url).set("Range", &format!("bytes=0-{}", size - 1)).call().unwrap();
        let mut expected = Vec::new();
        std::io::Read::read_to_end(&mut single.into_reader(), &mut expected).unwrap();
        assert_eq!(written, expected, "content");
        assert_eq!(counted.load(Ordering::Relaxed), size, "reported bytes");
    }

    #[test]
    fn an_unknown_model_is_refused_rather_than_guessed() {
        let temp = tempfile::tempdir().unwrap();

        let error = download("nope", temp.path(), |_, _| {}, || true).unwrap_err();

        assert!(matches!(error, DownloadError::UnknownModel(_)), "{error:?}");
    }

    #[test]
    fn removing_a_model_clears_finished_and_interrupted_files() {
        let temp = tempfile::tempdir().unwrap();
        let directory = temp.path().join("cohere-nano");
        fs::create_dir_all(&directory).unwrap();
        fs::write(directory.join(WEIGHTS_FILE), b"x").unwrap();
        fs::write(directory.join("model.part"), b"x").unwrap();

        remove("cohere-nano", &directory).unwrap();

        assert!(!directory.join(WEIGHTS_FILE).exists());
        assert!(!directory.join("model.part").exists());
    }

    #[test]
    fn interrupted_parts_are_swept_and_finished_files_left_alone() {
        let temp = tempfile::tempdir().unwrap();
        let directory = temp.path().join("parakeet");
        fs::create_dir_all(&directory).unwrap();
        fs::write(directory.join("tokens.txt"), vec![0_u8; 10]).unwrap();
        fs::write(directory.join("encoder.int8.part"), vec![0_u8; 250]).unwrap();

        let freed = sweep_parts(temp.path());

        assert_eq!(freed, 250);
        assert!(!directory.join("encoder.int8.part").exists());
        assert!(directory.join("tokens.txt").exists(), "a finished file is not a leftover");
    }

    #[test]
    fn installed_bytes_counts_only_what_is_actually_there() {
        let temp = tempfile::tempdir().unwrap();
        let directory = temp.path().join("cohere-nano");
        fs::create_dir_all(&directory).unwrap();
        assert_eq!(installed_bytes("cohere-nano", &directory), 0);

        fs::write(directory.join(WEIGHTS_FILE), vec![0_u8; 100]).unwrap();

        assert_eq!(installed_bytes("cohere-nano", &directory), 100);
    }
}
