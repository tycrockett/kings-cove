//! Runs the app directly on this machine's desktop backend (`cargo run -p kings-cove-app --features desktop`).

#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

#[cfg(target_os = "linux")]
use nsh_platform_linux as platform;
#[cfg(target_os = "macos")]
use nsh_platform_macos as platform;
#[cfg(target_os = "windows")]
use nsh_platform_windows as platform;

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
fn main() -> impl std::process::Termination {
    env_logger::init();
    let raw_assets = [
        std::path::PathBuf::from("app/assets"),
        std::path::PathBuf::from("assets"),
        std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/assets")),
    ]
    .into_iter()
    .find(|p| p.is_dir())
    .and_then(|p| p.canonicalize().ok());
    let asset_base = raw_assets.map(|dir| {
        // `assets!()` publishes crate files at `asset:/@kings-cove-app/<path>`.
        // Mirror that prefix for direct desktop runs (`cargo run --features desktop`)
        // via a lightweight symlink in the temp dir alongside the raw dir.
        #[cfg(unix)]
        {
            let root = std::env::temp_dir().join("kings-cove-desktop-assets");
            let link = root.join("@kings-cove-app");
            let _ = std::fs::create_dir_all(&root);
            let _ = std::fs::remove_file(&link);
            if std::os::unix::fs::symlink(&dir, &link).is_ok() {
                return platform::AssetBase::Directories(vec![root, dir]);
            }
        }
        platform::AssetBase::Directory(dir)
    });
    let size = parse_window_size().unwrap_or((820, 820));
    platform::run_app(
        platform::AppSource::Rust(platform::Root::of::<kings_cove_app::App>()),
        platform::AppOptions {
            title: "King's Cove".to_owned(),
            #[cfg(any(target_os = "linux", target_os = "windows"))]
            app_id: "dev.kingscove.app".to_owned(),
            // Square window by default for local desktop runs; override with `KC_WINDOW_SIZE` (`WxH` or `N`).
            size,
            // `KC_DATA_DIR` gives a window its own storage, and so its own
            // seat: several local players on one machine.
            data_dir: std::env::var_os("KC_DATA_DIR").map(std::path::PathBuf::from),
            asset_base,
            ..Default::default()
        },
    )
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
fn parse_window_size() -> Option<(i32, i32)> {
    let raw = std::env::var("KC_WINDOW_SIZE").ok()?;
    let trimmed = raw.trim();
    if let Some((w, h)) = trimmed.split_once(['x', 'X', ',']) {
        let w = w.trim().parse::<i32>().ok()?;
        let h = h.trim().parse::<i32>().ok()?;
        return (w > 0 && h > 0).then_some((w, h));
    }
    let side = trimmed.parse::<i32>().ok()?;
    (side > 0).then_some((side, side))
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
compile_error!("Run this binary on macOS, Windows or Linux; use `nsh run --target ios|android` for phones.");
