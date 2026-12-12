use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum DimMode {
    /// Places the dim overlay directly behind the active window in Z-order.
    /// Glass/acrylic windows (like Folio) see the dimmed backdrop through their glass!
    Backdrop,
    /// Places the dim overlay behind the taskbar and cuts a DWM-accurate rounded hole
    /// around the active window.
    Cutout,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum MultiMonitorMode {
    All,
    ActiveOnly,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ZenConfig {
    pub enabled: bool,
    pub mode: DimMode,
    /// Opacity percentage 10..=92
    pub dim_percent: u8,
    /// Hex color e.g. "#06080D"
    pub dim_color: String,
    /// Cutout corner radius in DIPs (for Cutout mode)
    pub corner_radius: i32,
    pub multi_monitor_mode: MultiMonitorMode,
    pub dim_on_desktop: bool,
    pub windhawk_taskbar_safe: bool,
    pub pause_on_fullscreen: bool,
    pub smooth_fade: bool,
    #[serde(default = "default_true")]
    pub keep_split_apps_bright: bool,
    #[serde(default = "default_true")]
    pub start_on_boot: bool,
    pub excluded_apps: Vec<String>,
}

impl Default for ZenConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            mode: DimMode::Backdrop,
            dim_percent: 55,
            dim_color: "#06080D".to_string(),
            corner_radius: 12,
            multi_monitor_mode: MultiMonitorMode::All,
            dim_on_desktop: false,
            windhawk_taskbar_safe: true,
            pause_on_fullscreen: true,
            smooth_fade: true,
            keep_split_apps_bright: true,
            start_on_boot: true,
            excluded_apps: vec![
                "snippingtool.exe".to_string(),
                "screenclippinghost.exe".to_string(),
            ],
        }
    }
}

pub fn config_path() -> PathBuf {
    let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
    base.join("ZenFocus").join("config.json")
}

pub fn load_config() -> ZenConfig {
    let path = config_path();
    if let Ok(raw) = fs::read_to_string(&path) {
        if let Ok(cfg) = serde_json::from_str::<ZenConfig>(&raw) {
            return cfg;
        }
    }
    let cfg = ZenConfig::default();
    let _ = save_config(&cfg);
    cfg
}

pub fn save_config(cfg: &ZenConfig) -> Result<(), String> {
    let path = config_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let json = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    fs::write(&path, json).map_err(|e| e.to_string())?;
    Ok(())
}

pub fn parse_hex_colorref(hex: &str) -> u32 {
    let clean = hex.trim().trim_start_matches('#');
    if clean.len() == 6 {
        if let (Ok(r), Ok(g), Ok(b)) = (
            u32::from_str_radix(&clean[0..2], 16),
            u32::from_str_radix(&clean[2..4], 16),
            u32::from_str_radix(&clean[4..6], 16),
        ) {
            // Win32 COLORREF is 0x00BBGGRR
            return (b << 16) | (g << 8) | r;
        }
    }
    0x000D0806 // fallback #06080D
}
