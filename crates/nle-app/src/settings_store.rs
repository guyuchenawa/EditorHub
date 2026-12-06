//! Atomic global settings persistence (`settings.json`) with corrupt-file `.bak` recovery
//! and cache directory footprint / cleanup helpers.
//!
//! Default location:
//! - Windows: `%APPDATA%\EditorHub\settings.json`
//! - macOS: `~/Library/Application Support/EditorHub/settings.json`
//! - Linux: `$XDG_CONFIG_HOME/EditorHub/settings.json` or `~/.config/EditorHub/settings.json`

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use nle_core::AppSettings;

#[derive(Debug, Clone)]
pub struct SettingsStore {
    path: PathBuf,
}

impl SettingsStore {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn for_project_dir(project_dir: &Path) -> Self {
        Self::new(resolve_settings_path(project_dir))
    }

    #[cfg(test)]
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn config_dir(&self) -> PathBuf {
        self.path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."))
    }

    /// Loads `AppSettings` from disk.
    ///
    /// - Missing file -> returns `AppSettings::default()`.
    /// - Corrupt JSON -> backs up the broken file to `settings.json.bak` and returns defaults.
    /// - Partial/older schema -> populates missing fields via `#[serde(default)]` + `.sanitized()`.
    pub fn load(&self) -> (AppSettings, Option<String>) {
        let Ok(raw) = fs::read_to_string(&self.path) else {
            return (AppSettings::default(), None);
        };
        match AppSettings::from_json_str(&raw) {
            Ok(settings) => (settings, None),
            Err(err) => {
                let bak = self.path.with_extension("json.bak");
                let _ = fs::copy(&self.path, &bak);
                (
                    AppSettings::default(),
                    Some(format!(
                        "Corrupt settings.json backed up to {} ({err}); restored defaults",
                        bak.display()
                    )),
                )
            }
        }
    }

    /// Atomically persists `AppSettings` by writing a `.tmp` sibling, flushing, and renaming.
    pub fn save(&self, settings: &AppSettings) -> Result<(), String> {
        let sanitized = settings.clone().sanitized();
        let json = sanitized
            .to_json_pretty()
            .map_err(|e| format!("serialize settings failed: {e}"))?;

        let lower = json.to_ascii_lowercase();
        if lower.contains("api_key") || lower.contains("sk-") {
            return Err("Refusing to write secret material into settings.json".to_string());
        }

        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("create settings dir failed: {e}"))?;
        }

        let tmp = self.path.with_extension("json.tmp");
        {
            let mut file =
                fs::File::create(&tmp).map_err(|e| format!("create tmp settings failed: {e}"))?;
            file.write_all(json.as_bytes())
                .map_err(|e| format!("write tmp settings failed: {e}"))?;
            file.write_all(b"\n")
                .map_err(|e| format!("write newline failed: {e}"))?;
            file.sync_all()
                .map_err(|e| format!("sync tmp settings failed: {e}"))?;
        }

        if fs::rename(&tmp, &self.path).is_err() {
            // Windows rename can fail if destination exists; remove & retry atomically.
            let _ = fs::remove_file(&self.path);
            fs::rename(&tmp, &self.path)
                .map_err(|e| format!("atomic rename settings.json failed: {e}"))?;
        }
        Ok(())
    }
}

pub fn resolve_settings_path(project_dir: &Path) -> PathBuf {
    #[cfg(test)]
    {
        project_dir.join(".settings.json")
    }
    #[cfg(not(test))]
    {
        #[cfg(target_os = "windows")]
        {
            std::env::var_os("APPDATA")
                .map(|p| PathBuf::from(p).join("EditorHub").join("settings.json"))
                .unwrap_or_else(|| project_dir.join(".settings.json"))
        }
        #[cfg(target_os = "macos")]
        {
            std::env::var_os("HOME")
                .map(|h| {
                    PathBuf::from(h)
                        .join("Library")
                        .join("Application Support")
                        .join("EditorHub")
                        .join("settings.json")
                })
                .unwrap_or_else(|| project_dir.join(".settings.json"))
        }
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        {
            std::env::var_os("XDG_CONFIG_HOME")
                .map(|p| PathBuf::from(p).join("EditorHub").join("settings.json"))
                .or_else(|| {
                    std::env::var_os("HOME").map(|h| {
                        PathBuf::from(h)
                            .join(".config")
                            .join("EditorHub")
                            .join("settings.json")
                    })
                })
                .unwrap_or_else(|| project_dir.join(".settings.json"))
        }
    }
}

pub fn compute_dirs_total_bytes(dirs: &[PathBuf]) -> u64 {
    fn walk(dir: &Path) -> u64 {
        let Ok(rd) = fs::read_dir(dir) else {
            return 0;
        };
        let mut sum = 0u64;
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_dir() {
                sum = sum.saturating_add(walk(&p));
            } else if let Ok(m) = entry.metadata() {
                sum = sum.saturating_add(m.len());
            }
        }
        sum
    }
    dirs.iter().map(|d| walk(d)).sum()
}

pub fn clear_cache_directories(dirs: &[PathBuf]) -> u64 {
    let mut freed = 0u64;
    for dir in dirs {
        let Ok(rd) = fs::read_dir(dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_file() {
                if let Ok(m) = entry.metadata() {
                    if fs::remove_file(&p).is_ok() {
                        freed = freed.saturating_add(m.len());
                    }
                }
            } else if p.is_dir() {
                let sz = compute_dirs_total_bytes(std::slice::from_ref(&p));
                if fs::remove_dir_all(&p).is_ok() {
                    freed = freed.saturating_add(sz);
                }
            }
        }
    }
    freed
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn atomic_save_load_and_corrupt_bak_recovery() {
        let dir = std::env::temp_dir().join(format!("nle_settings_store_{}", Uuid::new_v4().simple()));
        fs::create_dir_all(&dir).unwrap();
        let store = SettingsStore::new(dir.join("settings.json"));

        // 1. Save & reload atomically
        let mut s = AppSettings::default();
        s.general.language = "en-US".to_string();
        s.performance.vram_budget_mb = 1024;
        s.export.max_concurrent_jobs = 3;
        store.save(&s).expect("atomic save");
        assert!(store.path().exists());
        assert!(!store.path().with_extension("json.tmp").exists());

        let (loaded, warn) = store.load();
        assert!(warn.is_none());
        assert_eq!(loaded.general.language, "en-US");
        assert_eq!(loaded.performance.vram_budget_mb, 1024);
        assert_eq!(loaded.export.max_concurrent_jobs, 3);

        // 2. Corrupt JSON -> backed up to .json.bak and recovers default cleanly
        fs::write(store.path(), "{not valid json!!!").unwrap();
        let (recovered, warn2) = store.load();
        assert!(warn2.is_some());
        assert!(store.path().with_extension("json.bak").exists());
        assert_eq!(recovered, AppSettings::default());

        let _ = fs::remove_dir_all(&dir);
    }
}
