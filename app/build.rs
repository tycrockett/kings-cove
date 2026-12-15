//! Stamps the build with the commit it was made from (`KC_BUILD`), so the
//! home screen shows which version is running. On iOS targets, also compiles
//! the StoreKit 2 Swift bridge (`native/ios/KingsCoveStoreKit.swift`) into a
//! static library and links `StoreKit.framework`.

use std::{env, path::{Path, PathBuf}, process::Command};

fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).output().ok().filter(|o| o.status.success())?;
    let s = String::from_utf8(out.stdout).ok()?.trim().to_owned();
    (!s.is_empty()).then_some(s)
}

fn compile_ios_storekit() {
    let swift_src = Path::new("native/ios/KingsCoveStoreKit.swift");
    println!("cargo:rerun-if-changed={}", swift_src.display());

    let target = env::var("TARGET").unwrap_or_default();
    let is_sim = target.contains("sim") || target.starts_with("x86_64-apple-ios");
    let sdk = if is_sim { "iphonesimulator" } else { "iphoneos" };
    let swift_target = if target.starts_with("x86_64-") {
        "x86_64-apple-ios15.0-simulator"
    } else if is_sim {
        "arm64-apple-ios15.0-simulator"
    } else {
        "arm64-apple-ios15.0"
    };

    let sdk_path_out = Command::new("xcrun")
        .args(["--sdk", sdk, "--show-sdk-path"])
        .output()
        .expect("xcrun --show-sdk-path failed; install Xcode command line tools for iOS builds");
    assert!(sdk_path_out.status.success(), "xcrun --sdk {sdk} --show-sdk-path failed");
    let sdk_path = String::from_utf8(sdk_path_out.stdout).expect("utf8 sdk path").trim().to_owned();

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let lib_path = out_dir.join("libkingscove_storekit.a");

    let status = Command::new("xcrun")
        .args([
            "--sdk",
            sdk,
            "swiftc",
            "-O",
            "-parse-as-library",
            "-emit-library",
            "-static",
            "-target",
            swift_target,
            "-sdk",
            &sdk_path,
            "-o",
        ])
        .arg(&lib_path)
        .arg(swift_src)
        .status()
        .expect("failed to invoke xcrun swiftc for iOS StoreKit bridge");
    assert!(status.success(), "swiftc failed compiling {}", swift_src.display());

    println!("cargo:rustc-link-search=native={}", out_dir.display());
    println!("cargo:rustc-link-lib=static=kingscove_storekit");
    println!("cargo:rustc-link-lib=framework=StoreKit");
    println!("cargo:rustc-link-lib=framework=Foundation");

    // Add Swift toolchain runtime library search path for static Swift libs.
    if let Ok(tc_out) = Command::new("xcrun").args(["--sdk", sdk, "--find", "swiftc"]).output()
        && tc_out.status.success()
        && let Ok(swiftc_path) = String::from_utf8(tc_out.stdout)
        && let Some(usr_dir) = Path::new(swiftc_path.trim()).parent().and_then(Path::parent)
    {
        let swift_lib = usr_dir.join("lib/swift").join(sdk);
        if swift_lib.exists() {
            println!("cargo:rustc-link-search=native={}", swift_lib.display());
        }
    }
}

fn main() {
    // Rebuilt when HEAD moves: a new commit or another branch. The paths
    // come from git, so linked worktrees (where `.git` is a file) work too.
    println!("cargo:rerun-if-changed=build.rs");
    let common = git(&["rev-parse", "--git-common-dir"]);
    let watched = [git(&["rev-parse", "--git-path", "HEAD"])]
        .into_iter()
        .flatten()
        .chain(common.iter().flat_map(|c| [format!("{c}/refs/heads"), format!("{c}/packed-refs")]));
    for path in watched.filter(|p| Path::new(p).exists()) {
        println!("cargo:rerun-if-changed={path}");
    }
    let commit = git(&["rev-parse", "--short", "HEAD"]).unwrap_or_else(|| "dev".to_owned());
    println!("cargo:rustc-env=KC_BUILD={commit}");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("ios") {
        compile_ios_storekit();
    }
}
