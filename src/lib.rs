//! Brewlog: a coffee tasting journal for Linux and Android.
//!
//! The core (`model`, `store`, `merge`, `stats`, `tips`, `export`, `sync`) has
//! no UI dependency. `app` and `view` connect it to the Slint interface.

pub mod app;
pub mod demo;
pub mod export;
pub mod merge;
pub mod model;
pub mod paths;
pub mod stats;
pub mod store;
pub mod sync;
pub mod tips;
pub mod view;

/// Writes panic messages to `<data dir>/crash.log`, so problems on a phone
/// (where there is no terminal) can still be reported.
pub fn install_crash_log(data_dir: std::path::PathBuf) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = std::fs::create_dir_all(&data_dir);
        let line = format!("{} brewlog {}: {info}\n", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"), env!("CARGO_PKG_VERSION"));
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(data_dir.join("crash.log")) {
            let _ = f.write_all(line.as_bytes());
        }
        previous(info);
    }));
}

/// Android entry point (called by NativeActivity through android-activity).
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: slint::android::AndroidApp) {
    let internal = app
        .internal_data_path()
        .unwrap_or_else(|| std::path::PathBuf::from("/data/data/dev.brewlog.app/files"));
    let external = app.external_data_path();
    install_crash_log(internal.clone());
    slint::android::init(app).expect("Slint Android backend failed to start");
    if let Err(e) = app::run(paths::Paths::android(internal, external)) {
        eprintln!("brewlog: {e}");
    }
}
