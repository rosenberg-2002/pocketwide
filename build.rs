//! Puts the icon, the version and the sound decoder into the exe, with `windres` and `gcc`.
use std::{env, path::Path, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=assets");
    let version = env::var("CARGO_PKG_VERSION").unwrap();
    let out = env::var("OUT_DIR").unwrap() + "/app.o";
    let ok = Command::new("windres")
        .args(["assets/app.rc", "-O", "coff", "-o", &out])
        .arg(format!("-DVERSION_NUMBERS={},0", version.split('-').next().unwrap().replace('.', ",")))
        .arg(format!("-DVERSION_TEXT=\\\"{version}\\\""))
        .status()
        .is_ok_and(|s| s.success());
    if ok {
        println!("cargo:rustc-link-arg-bins={out}");
    } else {
        println!("cargo:warning=windres did not run, so the exe has no icon");
    }

    println!("cargo:rerun-if-changed=native/aac.c");
    let ffmpeg = env::var("CARGO_MANIFEST_DIR").unwrap() + "/.toolchain/ffmpeg/ffmpeg-9.0.2";
    let libs = ["libavcodec/libavcodec.a", "libavutil/libavutil.a"].map(|l| format!("{ffmpeg}/{l}"));
    assert!(libs.iter().all(|l| Path::new(l).exists()), "run native/build-ffmpeg.sh first");
    let out = env::var("OUT_DIR").unwrap() + "/aac.o";
    let ok = Command::new("gcc").args(["-O2", "-Wall", "-c", "native/aac.c", "-o", &out, "-I", &ffmpeg]).status();
    assert!(ok.is_ok_and(|s| s.success()), "gcc could not compile native/aac.c");
    // Key exchange for AirPlay. Old code from others, so its warnings are off.
    println!("cargo:rerun-if-changed=native/playfair");
    let dir = env::var("OUT_DIR").unwrap();
    let playfair = ["hand_garble", "modified_md5", "omg_hax", "playfair", "sap_hash"].map(|f| {
        let o = format!("{dir}/{f}.o");
        let ok = Command::new("gcc").args(["-O2", "-w", "-c", &format!("native/playfair/{f}.c"), "-o", &o]).status();
        assert!(ok.is_ok_and(|s| s.success()), "gcc could not compile {f}.c");
        o
    });
    for o in &playfair { println!("cargo:rustc-link-arg={o}") }
    // The C library again, as these come after Rust's own mention of it.
    for part in [&out, &libs[0], &libs[1]].map(String::as_str).into_iter().chain(["-lbcrypt", "-l:libwinpthread.a", "-lmingwex", "-lmsvcrt", "-lgcc", "-lkernel32"]) {
        println!("cargo:rustc-link-arg={part}");
    }
}
