//! Brewlog: a coffee tasting journal for Linux and Android.
//!
//! The core (`model`, `store`, `merge`, `stats`, `tips`, `export`, `sync`) has
//! no UI dependency. `app` and `view` connect it to the Slint interface.

pub mod app;
pub mod demo;
pub mod export;
pub mod geo;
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
        // On Android stderr goes nowhere; logcat is where the message can be read.
        #[cfg(target_os = "android")]
        android_log::error(&format!("panic: {info}"));
        previous(info);
    }));
}

/// Writes to Android's system log (logcat), under the tag "brewlog".
#[cfg(target_os = "android")]
pub mod android_log {
    use std::ffi::{CString, c_char, c_int};

    #[link(name = "log")]
    unsafe extern "C" {
        fn __android_log_write(prio: c_int, tag: *const c_char, text: *const c_char) -> c_int;
    }

    const INFO: c_int = 4;
    const ERROR: c_int = 6;

    fn write(prio: c_int, msg: &str) {
        if let Ok(text) = CString::new(msg.replace('\0', " ")) {
            // SAFETY: both pointers are valid NUL-terminated strings for the duration of the call.
            unsafe {
                __android_log_write(prio, c"brewlog".as_ptr(), text.as_ptr());
            }
        }
    }

    pub fn info(msg: &str) {
        write(INFO, msg);
    }

    pub fn error(msg: &str) {
        write(ERROR, msg);
    }
}

/// Android entry point (called by NativeActivity through android-activity).
/// Every step is logged so a start-up failure shows up in `adb logcat -s brewlog`.
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: slint::android::AndroidApp) {
    android_log::info(&format!("starting Brewlog {}", env!("CARGO_PKG_VERSION")));
    let internal = app
        .internal_data_path()
        .unwrap_or_else(|| std::path::PathBuf::from("/data/data/dev.brewlog.app/files"));
    let external = app.external_data_path();
    android_log::info(&format!("data dir {}, external {:?}", internal.display(), external));
    install_crash_log(internal.clone());
    if let Err(e) = slint::android::init(app) {
        android_log::error(&format!("Slint Android backend failed to start: {e}"));
        return;
    }
    android_log::info("Slint backend ready, opening the window");
    match app::run(paths::Paths::android(internal, external)) {
        Ok(()) => android_log::info("window closed normally"),
        Err(e) => android_log::error(&format!("the window couldn't run: {e}")),
    }
}
