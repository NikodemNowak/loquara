#![allow(clippy::expect_used)]

use std::env;

use slint_build::{CompilerConfiguration, DefaultTranslationContext};

const ICON: &str = "packaging/loquara.ico";

fn main() {
    let config = CompilerConfiguration::new()
        .with_style("fluent".into())
        .with_bundled_translations("lang")
        .with_default_translation_context(DefaultTranslationContext::None);
    slint_build::compile_with_config("ui/app.slint", config).expect("the interface does not compile");
    println!("cargo:rerun-if-changed=lang");
    println!("cargo:rerun-if-changed={ICON}");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon(ICON).set("ProductName", "Loquara").set("FileDescription", "Loquara");
        resource.compile().expect("no icon for the program");
    }
}
