//! Loading and saving the journal and the device-local settings.

use crate::model::{Journal, new_id, now_ms};
use serde::{Deserialize, Serialize};
use std::io;
use std::path::Path;

/// Device-local preferences. Never synced.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub device_id: String,
    pub liked_threshold: f64,
    pub coarser_is_higher: bool,
    /// Look up places and download map images from OpenStreetMap.
    pub show_maps: bool,
    /// "system", "light" or "dark".
    pub theme: String,
    pub host_enabled: bool,
    pub host_port: u16,
    pub pairing_code: String,
    pub remote_addr: String,
    pub remote_code: String,
    pub last_sync: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            device_id: new_id(),
            liked_threshold: 8.0,
            coarser_is_higher: true,
            show_maps: true,
            theme: "system".into(),
            host_enabled: false,
            host_port: 8765,
            pairing_code: new_pairing_code(),
            remote_addr: String::new(),
            remote_code: String::new(),
            last_sync: String::new(),
        }
    }
}

/// A random 6-digit code.
pub fn new_pairing_code() -> String {
    let b = *uuid::Uuid::new_v4().as_bytes();
    let n = u32::from_le_bytes([b[0], b[1], b[2], b[3]]) % 1_000_000;
    format!("{n:06}")
}

/// Missing file → empty journal. Unreadable JSON → the file is renamed to
/// `<name>.corrupt-<ms>` (never overwritten) and an empty journal is returned.
pub fn load_journal(path: &Path) -> Journal {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(_) => return Journal::default(),
    };
    match serde_json::from_str::<Journal>(&text) {
        Ok(j) => j,
        Err(e) => {
            let mut aside = path.as_os_str().to_owned();
            aside.push(format!(".corrupt-{}", now_ms()));
            eprintln!("brewlog: {} is unreadable ({e}); moved it to {:?}", path.display(), aside);
            let _ = std::fs::rename(path, &aside);
            Journal::default()
        }
    }
}

/// Serialises saves within this process (the sync thread and the UI can save at once).
static SAVE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Saves atomically, keeping the previous version as `<name>.bak`.
pub fn save_journal(path: &Path, j: &Journal) -> io::Result<()> {
    let text = serde_json::to_string_pretty(j).map_err(io::Error::other)?;
    let _guard = SAVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if path.exists() {
        let mut bak = path.as_os_str().to_owned();
        bak.push(".bak");
        std::fs::copy(path, &bak)?;
    }
    write_atomic(path, &text)
}

pub fn load_settings(path: &Path) -> Settings {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

pub fn save_settings(path: &Path, s: &Settings) -> io::Result<()> {
    write_atomic(path, &serde_json::to_string_pretty(s).map_err(io::Error::other)?)
}

fn write_atomic(path: &Path, text: &str) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // A unique temporary name, so two writers never share one half-written file.
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(".tmp-{}-{n}", std::process::id()));
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Coffee, Journal};
    use std::path::PathBuf;

    fn tmpdir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("brewlog-test-{name}-{}", crate::model::new_id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn journal_round_trip() {
        let d = tmpdir("rt");
        let p = d.join("brewlog.json");
        let mut j = Journal::default();
        j.upsert_coffee(Coffee { roaster: "Onyx".into(), ..Coffee::default() });
        save_journal(&p, &j).unwrap();
        assert_eq!(load_journal(&p), j);
    }

    #[test]
    fn second_save_keeps_backup() {
        let d = tmpdir("bak");
        let p = d.join("brewlog.json");
        save_journal(&p, &Journal::default()).unwrap();
        save_journal(&p, &Journal::default()).unwrap();
        assert!(d.join("brewlog.json.bak").exists());
        let leftovers = std::fs::read_dir(&d).unwrap().filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp")).count();
        assert_eq!(leftovers, 0);
    }

    #[test]
    fn missing_file_is_empty_journal() {
        let d = tmpdir("missing");
        assert_eq!(load_journal(&d.join("brewlog.json")), Journal::default());
    }

    #[test]
    fn corrupt_file_is_set_aside_not_overwritten() {
        let d = tmpdir("corrupt");
        let p = d.join("brewlog.json");
        std::fs::write(&p, "{ not json").unwrap();
        assert_eq!(load_journal(&p), Journal::default());
        let kept: Vec<_> = std::fs::read_dir(&d).unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().starts_with("brewlog.json.corrupt-"))
            .collect();
        assert_eq!(kept.len(), 1);
        assert_eq!(std::fs::read_to_string(kept[0].path()).unwrap(), "{ not json");
    }

    #[test]
    fn concurrent_saves_never_fail_or_corrupt() {
        // The sync server thread and the UI thread can save at the same moment.
        let d = tmpdir("concurrent");
        let p = d.join("brewlog.json");
        let handles: Vec<_> = (0..8)
            .map(|i| {
                let p = p.clone();
                std::thread::spawn(move || {
                    let mut j = Journal::default();
                    for _ in 0..200 {
                        j.upsert_coffee(Coffee { roaster: format!("thread {i}"), ..Coffee::default() });
                    }
                    for _ in 0..40 {
                        save_journal(&p, &j).expect("save failed");
                    }
                })
            })
            .collect();
        for h in handles {
            h.join().expect("a saving thread panicked");
        }
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(serde_json::from_str::<Journal>(&text).is_ok(), "saved file is not valid JSON");
    }

    #[test]
    fn missing_settings_get_defaults() {
        let d = tmpdir("settings");
        let s = load_settings(&d.join("settings.json"));
        assert_eq!(s.liked_threshold, 8.0);
        assert!(s.coarser_is_higher);
        assert_eq!(s.host_port, 8765);
        assert_eq!(s.pairing_code.len(), 6);
        assert!(s.pairing_code.chars().all(|c| c.is_ascii_digit()));
        assert_eq!(s.device_id.len(), 36);
    }

    #[test]
    fn settings_round_trip() {
        let d = tmpdir("settings-rt");
        let p = d.join("settings.json");
        let s = Settings { remote_addr: "192.168.1.20".into(), ..Settings::default() };
        save_settings(&p, &s).unwrap();
        assert_eq!(load_settings(&p), s);
    }
}
