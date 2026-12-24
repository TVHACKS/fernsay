use std::{env, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=src/speech.c");
    println!("cargo:rerun-if-changed=fernsay.rc");
    println!("cargo:rerun-if-changed=fernsay.ico");
    println!("cargo:rerun-if-env-changed=FERNSAY_WINLIB");
    if env::var("CARGO_CFG_TARGET_OS").unwrap() != "windows" {
        return; // the tests for cleanup.rs also run on Linux
    }
    let root = PathBuf::from(env::var("FERNSAY_WINLIB").expect("set FERNSAY_WINLIB, see build.sh"));
    let arch = if env::var("CARGO_CFG_TARGET_ARCH").unwrap() == "aarch64" { "arm64" } else { "x64" };
    cc::Build::new().file("src/speech.c").include(&root).compile("fernsay_speech");
    // The icon and name Windows shows for the program.
    let res = PathBuf::from(env::var("OUT_DIR").unwrap()).join("fernsay.o");
    let ok = std::process::Command::new(format!("{}-w64-mingw32-windres", env::var("CARGO_CFG_TARGET_ARCH").unwrap())).args(["-O", "coff", "fernsay.rc", "-o"]).arg(&res).status();
    assert!(ok.expect("windres from llvm-mingw").success());
    println!("cargo:rustc-link-arg-bins={}", res.display());
    println!("cargo:rustc-link-search=native={}", root.join(format!("sherpa-onnx-v2.0.4-win-{arch}-shared-MT-Release-no-tts-lib/lib")).display());
    println!("cargo:rustc-link-lib=dylib=sherpa-onnx-c-api");
}
