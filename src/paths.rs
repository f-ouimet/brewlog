//! Where Brewlog keeps its data and writes exports, per platform.

use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq)]
pub struct Paths {
    pub data_dir: PathBuf,
    pub export_dir: PathBuf,
    /// Used when `export_dir` can't be written (Android without shared-storage access).
    pub export_fallback_dir: Option<PathBuf>,
    /// Folders searched for `.json` backups to import.
    pub import_dirs: Vec<PathBuf>,
}

impl Paths {
    pub fn journal_file(&self) -> PathBuf {
        self.data_dir.join("brewlog.json")
    }

    pub fn settings_file(&self) -> PathBuf {
        self.data_dir.join("settings.json")
    }

    /// Linux/desktop locations. `BREWLOG_DATA_DIR` overrides the data folder,
    /// otherwise `$XDG_DATA_HOME/brewlog`, otherwise `~/.local/share/brewlog`.
    pub fn desktop() -> Paths {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
        let data = std::env::var_os("BREWLOG_DATA_DIR")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("XDG_DATA_HOME").map(|x| PathBuf::from(x).join("brewlog")));
        let has_documents = home.join("Documents").is_dir();
        Paths::desktop_from(data, home, has_documents)
    }

    pub fn desktop_from(data_override: Option<PathBuf>, home: PathBuf, has_documents: bool) -> Paths {
        let data_dir = data_override.unwrap_or_else(|| home.join(".local/share/brewlog"));
        let export_dir = if has_documents { home.join("Documents/Brewlog") } else { home.join("Brewlog") };
        Paths {
            data_dir,
            export_fallback_dir: None,
            import_dirs: vec![export_dir.clone(), home.join("Downloads")],
            export_dir,
        }
    }

    /// Android locations: private app storage for data, `Download/Brewlog` for exports.
    #[cfg(target_os = "android")]
    pub fn android(internal: PathBuf, external: Option<PathBuf>) -> Paths {
        let export_dir = PathBuf::from("/storage/emulated/0/Download/Brewlog");
        let mut import_dirs = vec![export_dir.clone()];
        if let Some(e) = &external {
            import_dirs.push(e.clone());
        }
        Paths { data_dir: internal, export_dir, export_fallback_dir: external, import_dirs }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_dir_override_is_honoured() {
        let p = Paths::desktop_from(Some("/tmp/bl-data".into()), "/home/u".into(), false);
        assert_eq!(p.data_dir, std::path::PathBuf::from("/tmp/bl-data"));
        assert_eq!(p.journal_file(), std::path::PathBuf::from("/tmp/bl-data/brewlog.json"));
        assert_eq!(p.settings_file(), std::path::PathBuf::from("/tmp/bl-data/settings.json"));
    }

    #[test]
    fn desktop_defaults() {
        let p = Paths::desktop_from(None, "/home/u".into(), true);
        assert_eq!(p.data_dir, std::path::PathBuf::from("/home/u/.local/share/brewlog"));
        assert_eq!(p.export_dir, std::path::PathBuf::from("/home/u/Documents/Brewlog"));
        assert!(p.import_dirs.contains(&std::path::PathBuf::from("/home/u/Downloads")));
        let p = Paths::desktop_from(None, "/home/u".into(), false);
        assert_eq!(p.export_dir, std::path::PathBuf::from("/home/u/Brewlog"));
    }
}
