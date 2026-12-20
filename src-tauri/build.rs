use std::path::{Path, PathBuf};

fn main() {
    stage_transcribe_runtime();
    tauri_build::build();
}

/// Copies transcribe.cpp's shared libraries next to the executable.
///
/// On Windows x64 the engine is a shared `transcribe.dll` plus ggml backend
/// modules (one CPU module per instruction-set tier, and Vulkan) that are
/// loaded at run time from the directory holding `transcribe.dll`. They are
/// staged twice: into `transcribe-libs/`, which the installer places beside
/// `loquara.exe`, and into the cargo profile directory, so `tauri dev` and
/// `cargo test` find them beside their own executables.
///
/// The C++ libraries import the Visual C++ runtime. Copies of it travel with
/// them, so a machine without the redistributable installed still starts.
fn stage_transcribe_runtime() {
    println!("cargo:rerun-if-env-changed=DEP_TRANSCRIBE_CPP_RUNTIME_DIR");
    println!("cargo:rerun-if-env-changed=DEP_TRANSCRIBE_CPP_MODULE_DIR");
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let staged = manifest.join("transcribe-libs");
    std::fs::create_dir_all(&staged).expect("create transcribe-libs");

    // A static build (macOS) has nothing to ship.
    let Some(runtime) = std::env::var_os("DEP_TRANSCRIBE_CPP_RUNTIME_DIR") else {
        // Remove any stale staged libraries when switching to a static build.
        if let Ok(entries) = std::fs::read_dir(&staged) {
            for entry in entries.flatten() {
                let _ = std::fs::remove_file(entry.path());
            }
        }
        return;
    };
    let mut dirs = vec![PathBuf::from(runtime)];
    if let Some(modules) = std::env::var_os("DEP_TRANSCRIBE_CPP_MODULE_DIR") {
        dirs.push(PathBuf::from(modules));
    }

    let mut libraries = Vec::new();
    for dir in &dirs {
        println!("cargo:rerun-if-changed={}", dir.display());
        for entry in std::fs::read_dir(dir).unwrap_or_else(|error| panic!("read {}: {error}", dir.display())).flatten() {
            let path = entry.path();
            let name = path.file_name().and_then(|name| name.to_str()).unwrap_or("");
            if name.ends_with(".dll") || name.ends_with(".so") || name.contains(".so.") || name.ends_with(".dylib") {
                libraries.push(path);
            }
        }
    }
    assert!(!libraries.is_empty(), "no transcribe.cpp runtime libraries under {dirs:?}");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let system = PathBuf::from(std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into())).join("System32");
        for name in ["msvcp140.dll", "msvcp140_1.dll", "msvcp140_2.dll", "vcruntime140.dll", "vcruntime140_1.dll"] {
            let path = system.join(name);
            if path.is_file() {
                libraries.push(path);
            }
        }
    }

    let wanted_names: std::collections::HashSet<_> = libraries
        .iter()
        .filter_map(|p| p.file_name().map(std::ffi::OsStr::to_os_string))
        .collect();
    if let Ok(entries) = std::fs::read_dir(&staged) {
        for entry in entries.flatten() {
            if !wanted_names.contains(&entry.file_name()) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }

    let profile_dir = profile_dir();
    for library in &libraries {
        let name = library.file_name().unwrap();
        copy(library, &staged.join(name));
        if let Some(dir) = &profile_dir {
            copy(library, &dir.join(name));
            // Integration tests and examples run from `deps/`.
            copy(library, &dir.join("deps").join(name));
        }
    }
}

/// `target/<profile>`, three levels above this build script's OUT_DIR.
fn profile_dir() -> Option<PathBuf> {
    let out = PathBuf::from(std::env::var_os("OUT_DIR")?);
    out.ancestors().nth(3).map(Path::to_path_buf)
}

fn copy(from: &Path, to: &Path) {
    if let Some(parent) = to.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    // A running app or test holds its DLLs open; an identical copy is fine.
    if std::fs::metadata(to).is_ok_and(|meta| std::fs::metadata(from).is_ok_and(|src| src.len() == meta.len())) {
        return;
    }
    std::fs::copy(from, to).unwrap_or_else(|error| panic!("copy {} -> {}: {error}", from.display(), to.display()));
}
