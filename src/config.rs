use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

pub const DEFAULT_MODEL_ID: &str = "qwen3-asr-1.7b:q8_0";

fn default_true() -> bool {
    true
}

fn default_auto_stop_ms() -> u64 {
    0
}

fn default_max_record_seconds() -> u64 {
    90
}

fn default_vad_threshold() -> f64 {
    0.45
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub hotkey: String,
    #[serde(default)]
    pub left_handed: bool,
    pub input_mode: String,
    pub swallow_hotkey: bool,
    pub auto_paste: bool,
    pub restore_clipboard: bool,
    pub paste_delay_ms: u64,
    pub restore_clipboard_delay_ms: u64,
    pub sound_effects: bool,
    #[serde(default = "default_true")]
    pub show_hud: bool,
    #[serde(default = "default_true")]
    pub minimize_to_tray: bool,
    #[serde(default = "default_auto_stop_ms")]
    pub auto_stop_silence_ms: u64,
    #[serde(default = "default_max_record_seconds")]
    pub max_record_seconds: u64,
    pub selected_model_id: String,
    pub device: String,
    pub language: String,
    pub mic_device: Option<String>,
    pub min_duration_sec: f32,
    pub silence_rms_threshold: f32,
    #[serde(default = "default_true")]
    pub vad_enabled: bool,
    #[serde(default = "default_vad_threshold")]
    pub vad_threshold: f64,
    pub keywords_alpha: f64,
    #[serde(default = "default_true")]
    pub keywords_guard: bool,
    pub preload_model: bool,
    pub auto_unload_seconds: u64,
    pub auto_scan_enabled: bool,
    pub auto_scan_dirs: Vec<String>,
    pub model_paths: BTreeMap<String, String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            hotkey: "lctrl".to_string(),
            left_handed: false,
            input_mode: "toggle".to_string(),
            swallow_hotkey: true,
            auto_paste: true,
            restore_clipboard: true,
            paste_delay_ms: 50,
            restore_clipboard_delay_ms: 450,
            sound_effects: true,
            show_hud: true,
            minimize_to_tray: true,
            auto_stop_silence_ms: 0,
            max_record_seconds: 90,
            selected_model_id: DEFAULT_MODEL_ID.to_string(),
            device: "auto".to_string(),
            language: "ja".to_string(),
            mic_device: None,
            min_duration_sec: 0.25,
            silence_rms_threshold: 0.0005,
            vad_enabled: true,
            vad_threshold: 0.45,
            keywords_alpha: 1.5,
            keywords_guard: true,
            preload_model: true,
            auto_unload_seconds: 0,
            auto_scan_enabled: true,
            auto_scan_dirs: Vec::new(),
            model_paths: BTreeMap::new(),
        }
    }
}

pub fn load_or_create_config(path: &Path) -> AppConfig {
    if path.is_file() {
        if let Ok(text) = fs::read_to_string(path) {
            if let Ok(cfg) = serde_json::from_str::<AppConfig>(&text) {
                return cfg;
            }
        }
    }
    let cfg = AppConfig::default();
    let _ = save_config(path, &cfg);
    cfg
}

pub fn save_config(path: &Path, cfg: &AppConfig) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("failed to create config dir: {e}"))?;
    }
    let json = serde_json::to_string_pretty(cfg)
        .map_err(|e| format!("failed to serialize config: {e}"))?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, format!("{json}\n"))
        .map_err(|e| format!("failed to write temp config: {e}"))?;
    fs::rename(&tmp, path).map_err(|e| format!("failed to save config: {e}"))
}
