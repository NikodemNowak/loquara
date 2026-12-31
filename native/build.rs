use std::path::PathBuf;
use std::{env, fs};

use slint_build::{CompilerConfiguration, DefaultTranslationContext};

const ICON: &str = "ui/icons/icon-256.png";

fn main() {
    let config = CompilerConfiguration::new()
        .with_style("fluent".into())
        .with_bundled_translations("lang")
        .with_default_translation_context(DefaultTranslationContext::None);
    slint_build::compile_with_config("ui/app.slint", config).expect("the interface does not compile");
    println!("cargo:rerun-if-changed=lang");
    println!("cargo:rerun-if-changed={ICON}");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let icon = PathBuf::from(env::var("OUT_DIR").unwrap()).join("loquara.ico");
        fs::write(&icon, ico(&fs::read(ICON).unwrap())).unwrap();
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon(icon.to_str().unwrap()).set("ProductName", "Loquara");
        resource.compile().expect("no icon for the program");
    }
}

/// An icon file can hold a PNG as it is; it needs only a header. A size of 0 means 256.
fn ico(png: &[u8]) -> Vec<u8> {
    let mut file = vec![0, 0, 1, 0, 1, 0, 0, 0, 0, 0, 1, 0, 32, 0];
    file.extend((png.len() as u32).to_le_bytes());
    file.extend(22u32.to_le_bytes());
    file.extend(png);
    file
}
