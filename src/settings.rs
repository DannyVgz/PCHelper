use std::fs;
use std::path::{Path, PathBuf};

use directories::ProjectDirs;
use serde::{Deserialize, Serialize};

pub const MIN_TRANSPARENCY: f32 = 0.35;
pub const MAX_TRANSPARENCY: f32 = 1.0;

pub const ALL_PAGE_IDS: [&str; 9] = [
    "storage",
    "performance",
    "app_usage",
    "network",
    "device",
    "system_info",
    "notifications",
    "music",
    "tabs",
];

pub const THEME_IDS: [&str; 6] = [
    "translucent_dark",
    "solid_slate",
    "solid_obsidian",
    "solid_midnight",
    "solid_forest",
    "solid_burgundy",
];

pub fn theme_label(id: &str) -> &'static str {
    match id {
        "solid_slate" => "Solid Slate",
        "solid_obsidian" => "Solid Obsidian",
        "solid_midnight" => "Solid Midnight",
        "solid_forest" => "Solid Forest",
        "solid_burgundy" => "Solid Burgundy",
        _ => "Translucent Dark",
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub auto_rotate: bool,
    pub rotation_interval_secs: u64,
    pub pause_on_hover: bool,
    pub enabled_pages: Vec<String>,
    pub always_on_top: bool,
    pub click_through: bool,
    pub transparency: f32,
    pub theme: String,
    pub low_disk_threshold_percent: f32,
    pub refresh_interval_ms: u64,
    pub idle_timeout_secs: u64,
    pub start_with_os: bool,
    pub ping_enabled: bool,
    pub ping_host: String,
    pub window_x: Option<i32>,
    pub window_y: Option<i32>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            auto_rotate: true,
            rotation_interval_secs: 8,
            pause_on_hover: true,
            enabled_pages: ALL_PAGE_IDS.iter().map(|s| (*s).to_string()).collect(),
            always_on_top: true,
            click_through: false,
            transparency: 0.82,
            theme: "translucent_dark".to_string(),
            low_disk_threshold_percent: 15.0,
            refresh_interval_ms: 2000,
            idle_timeout_secs: 300,
            start_with_os: false,
            ping_enabled: false,
            ping_host: "1.1.1.1".to_string(),
            window_x: None,
            window_y: None,
        }
    }
}

impl Settings {
    /// Returns card background opacity clamped to a readable range.
    pub fn clamped_transparency(&self) -> f32 {
        self.transparency.clamp(MIN_TRANSPARENCY, MAX_TRANSPARENCY)
    }

    pub fn project_dirs() -> Option<ProjectDirs> {
        ProjectDirs::from("com", "pchelper", "PCHelper")
    }

    pub fn config_path() -> Option<PathBuf> {
        Self::project_dirs().map(|d| d.config_dir().join("settings.json"))
    }

    pub fn data_dir() -> Option<PathBuf> {
        Self::project_dirs().map(|d| d.data_local_dir().to_path_buf())
    }

    pub fn load() -> Self {
        match Self::config_path() {
            Some(path) => Self::load_from(&path),
            None => Self::default(),
        }
    }

    pub fn load_from(path: &Path) -> Self {
        let Ok(raw) = fs::read_to_string(path) else {
            return Self::default();
        };
        serde_json::from_str(&raw).unwrap_or_default()
    }

    pub fn save(&self) -> Result<(), String> {
        let Some(path) = Self::config_path() else {
            return Err("Could not determine OS config directory".to_string());
        };
        self.save_to(&path)
    }

    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("create_dir_all: {e}"))?;
        }
        let json = serde_json::to_string_pretty(self).map_err(|e| format!("serialize: {e}"))?;
        fs::write(path, json).map_err(|e| format!("write: {e}"))
    }

    /// Maps `enabled_pages` keys to 0..=5 page indices, preserving user order.
    /// Guarantees at least `[0]` if all pages were disabled or invalid.
    pub fn ordered_page_indices(&self) -> Vec<i32> {
        let mut out = Vec::new();
        for key in &self.enabled_pages {
            if let Some(idx) = page_key_to_index(key) {
                if !out.contains(&idx) {
                    out.push(idx);
                }
            }
        }
        if out.is_empty() {
            out.push(0);
        }
        out
    }

    /// Reorders an enabled page from `from_idx` to `to_idx` in `enabled_pages`.
    pub fn reorder_enabled_page(&mut self, from_idx: usize, to_idx: usize) -> bool {
        if from_idx >= self.enabled_pages.len()
            || to_idx >= self.enabled_pages.len()
            || from_idx == to_idx
        {
            return false;
        }
        let item = self.enabled_pages.remove(from_idx);
        self.enabled_pages.insert(to_idx, item);
        true
    }
}

pub fn page_key_to_index(key: &str) -> Option<i32> {
    match key {
        "storage" => Some(0),
        "performance" => Some(1),
        "app_usage" => Some(2),
        "network" => Some(3),
        "device" => Some(4),
        "system_info" => Some(5),
        "notifications" => Some(6),
        "music" => Some(7),
        "tabs" => Some(8),
        _ => None,
    }
}

pub fn page_key_to_label(key: &str) -> &'static str {
    match key {
        "storage" => "Storage",
        "performance" => "Performance",
        "app_usage" => "App Usage",
        "network" => "Network",
        "device" => "Device Status",
        "system_info" => "System Info",
        "notifications" => "Notifications",
        "music" => "Music",
        "tabs" => "Open Apps",
        _ => "Unknown",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_spec() {
        let s = Settings::default();
        assert!(s.auto_rotate);
        assert_eq!(s.rotation_interval_secs, 8);
        assert!(s.pause_on_hover);
        assert_eq!(s.enabled_pages.len(), 9);
        assert!(s.always_on_top);
        assert!(!s.click_through);
        assert!((s.transparency - 0.82).abs() < f32::EPSILON);
        assert_eq!(s.theme, "translucent_dark");
        assert!((s.low_disk_threshold_percent - 15.0).abs() < f32::EPSILON);
        assert_eq!(s.refresh_interval_ms, 2000);
        assert_eq!(s.idle_timeout_secs, 300);
        assert!(!s.start_with_os);
        assert!(!s.ping_enabled);
        assert_eq!(s.ping_host, "1.1.1.1");
        assert_eq!(s.window_x, None);
        assert_eq!(s.window_y, None);
    }

    #[test]
    fn clamped_transparency_bounds() {
        let mut s = Settings::default();
        s.transparency = 0.05;
        assert!((s.clamped_transparency() - MIN_TRANSPARENCY).abs() < f32::EPSILON);

        s.transparency = 1.5;
        assert!((s.clamped_transparency() - MAX_TRANSPARENCY).abs() < f32::EPSILON);

        s.transparency = 0.75;
        assert!((s.clamped_transparency() - 0.75).abs() < f32::EPSILON);
    }

    #[test]
    fn json_roundtrip_and_file_persistence() {
        let mut original = Settings::default();
        original.rotation_interval_secs = 15;
        original.theme = "solid_obsidian".to_string();
        original.ping_enabled = true;
        original.ping_host = "8.8.8.8".to_string();
        original.window_x = Some(120);
        original.window_y = Some(240);

        let dir = std::env::temp_dir().join(format!("pchelper_test_{}", std::process::id()));
        let file = dir.join("settings.json");
        original.save_to(&file).expect("save_to");
        let loaded = Settings::load_from(&file);
        assert_eq!(original, loaded);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ordered_page_indices_preserves_order_and_guards_empty() {
        let mut s = Settings::default();
        s.enabled_pages = vec![
            "system_info".into(),
            "device".into(),
            "network".into(),
            "invalid".into(),
            "device".into(),
        ];
        assert_eq!(s.ordered_page_indices(), vec![5, 4, 3]);

        s.enabled_pages.clear();
        assert_eq!(s.ordered_page_indices(), vec![0]);
    }

    #[test]
    fn reorder_enabled_page_moves_items_safely() {
        let mut s = Settings::default();
        assert!(s.reorder_enabled_page(0, 2));
        assert_eq!(s.enabled_pages[0], "performance");
        assert_eq!(s.enabled_pages[1], "app_usage");
        assert_eq!(s.enabled_pages[2], "storage");
        assert!(!s.reorder_enabled_page(99, 0));
        assert!(!s.reorder_enabled_page(1, 1));
    }
}
