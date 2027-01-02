//! Native Rust stdio MCP (Model Context Protocol) server for `CodeVoiceInput-Rust`.
//!
//! Runs non-elevated as a console-subsystem binary (`code-voice-input-mcp.exe`).
//! Bridges live GUI actions to the elevated `code-voice-input.exe` over authenticated
//! loopback NDJSON IPC (`ipc.json`), and handles standalone operations directly
//! (config, vocab, model catalog, history, WAV transcription, and elevated launch).

use std::fs;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{json, Map, Value};

use code_voice_input::audio_in::{self, SAMPLE_RATE};
use code_voice_input::config::{self, AppConfig};
use code_voice_input::ipc::{self, IpcClientError};
use code_voice_input::speech_asr::{self, SpeechAsrEngine, MODEL_CATALOG};
use code_voice_input::vocab::{RegexRule, VocabManager, DEFAULT_PROMPT_TERM_LIMIT};
use code_voice_input::win32_io;

const SERVER_NAME: &str = "code-voice-input";
const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");

fn app_root() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if dir.join("runtime").is_dir() {
                return dir.to_path_buf();
            }
        }
    }
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

fn tool_def(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": {
            "type": "object",
            "properties": properties,
            "required": required,
        }
    })
}

fn list_tools() -> Vec<Value> {
    vec![
        tool_def(
            "get_status",
            "Return live GUI status (running, elevated, active model, backend, VAD, target window, last transcription) or standalone status when the GUI is closed.",
            json!({}),
            &[],
        ),
        tool_def(
            "list_models",
            "List all supported ASR models, local GGUF availability, live loaded state (when GUI is running), sizes, execution paths, and hint capabilities.",
            json!({}),
            &[],
        ),
        tool_def(
            "load_model",
            "Load a downloaded ASR model into the running GUI (GPU CUDA FlashAttention or CPU).",
            json!({
                "model_id": { "type": "string", "description": "Catalog model ID (e.g. qwen3-asr-1.7b:q8_0, haas-ja-v1.0:q8_0)." }
            }),
            &["model_id"],
        ),
        tool_def(
            "unload_model",
            "Unload the active ASR model in the running GUI to immediately release VRAM.",
            json!({}),
            &[],
        ),
        tool_def(
            "start_recording",
            "Start microphone voice recording inside the running GUI.",
            json!({}),
            &[],
        ),
        tool_def(
            "stop_recording",
            "Stop microphone recording inside the running GUI and optionally wait for transcription and auto-paste result.",
            json!({
                "wait": { "type": "boolean", "description": "Wait for transcription to finish and return the result (default: true)." }
            }),
            &[],
        ),
        tool_def(
            "cancel_recording",
            "Cancel an active microphone recording inside the running GUI without transcribing or pasting.",
            json!({}),
            &[],
        ),
        tool_def(
            "transcribe_wav",
            "Transcribe a local RIFF/WAVE file (16-bit PCM or 32-bit float) directly using speech.cpp CUDA FlashAttention / CPU + Silero VAD + vocab post-processing.",
            json!({
                "wav_path": { "type": "string", "description": "Absolute path to the WAV file." },
                "model_id": { "type": "string", "description": "Optional catalog model ID (defaults to selected_model_id in config.json)." },
                "use_vad": { "type": "boolean", "description": "Enable Silero VAD v6.2 filtering if available (default: true)." }
            }),
            &["wav_path"],
        ),
        tool_def(
            "get_config",
            "Read current config.json settings.",
            json!({}),
            &[],
        ),
        tool_def(
            "update_config",
            "Partially update config.json settings. Automatically syncs with the running GUI and WH_KEYBOARD_LL hook when live.",
            json!({
                "hotkey": { "type": "string", "description": "lctrl | rctrl | ctrl+shift+space | alt+space | f9" },
                "left_handed": { "type": "boolean", "description": "true switches control key to Right Ctrl; false switches to Left Ctrl." },
                "input_mode": { "type": "string", "description": "toggle | push_to_talk" },
                "swallow_hotkey": { "type": "boolean" },
                "auto_paste": { "type": "boolean" },
                "restore_clipboard": { "type": "boolean" },
                "sound_effects": { "type": "boolean" },
                "show_hud": { "type": "boolean" },
                "minimize_to_tray": { "type": "boolean" },
                "vad_enabled": { "type": "boolean" },
                "vad_threshold": { "type": "number" },
                "auto_stop_silence_ms": { "type": "integer" },
                "max_record_seconds": { "type": "integer" },
                "auto_unload_seconds": { "type": "integer" },
                "selected_model_id": { "type": "string" },
                "language": { "type": "string" },
                "keywords_alpha": { "type": "number" },
                "keywords_guard": { "type": "boolean" },
                "auto_scan_enabled": { "type": "boolean", "description": "Enable automatic scanning of project directories into hotwords." },
                "auto_scan_dirs": { "type": "array", "items": { "type": "string" }, "description": "List of directories to scan for repository/project names." }
            }),
            &[],
        ),
        tool_def(
            "rescan_dirs",
            "Reload auto_scan_enabled/auto_scan_dirs from config.json and rescan project directories into hotwords (syncs with running GUI if live).",
            json!({}),
            &[],
        ),
        tool_def(
            "get_vocab",
            "Read current vocab.json terms, replacements, regex rules, and blocklist. Use optional `query` to filter entries without dumping the whole dictionary.",
            json!({
                "query": { "type": "string", "description": "Optional case-insensitive substring filter across all vocabulary sections." }
            }),
            &[],
        ),
        tool_def(
            "edit_vocab",
            "Batch add/remove prompt terms, extra hotwords, literal replacements, regex rules (validated and upserted by pattern+flags), or blocklist entries in vocab.json. Saves a 1-generation vocab.prev.json backup before writing and force-reloads the running GUI.",
            json!({
                "add_prompt_terms": { "type": "array", "items": { "type": "string" } },
                "promote_to_front": { "type": "boolean", "description": "Insert/promote add_prompt_terms at the front of initial_prompt_terms so they are inside the active top-35 ASR prompt window (default: true)." },
                "remove_prompt_terms": { "type": "array", "items": { "type": "string" } },
                "add_extra_hotwords": { "type": "array", "items": { "type": "string" } },
                "remove_extra_hotwords": { "type": "array", "items": { "type": "string" } },
                "add_replacements": { "type": "object", "additionalProperties": { "type": "string" } },
                "remove_replacements": { "type": "array", "items": { "type": "string" } },
                "add_regex_rule": {
                    "type": "object",
                    "properties": {
                        "pattern": { "type": "string" },
                        "replacement": { "type": "string" },
                        "flags": { "type": "string" }
                    },
                    "required": ["pattern", "replacement"]
                },
                "add_regex_rules": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "pattern": { "type": "string" },
                            "replacement": { "type": "string" },
                            "flags": { "type": "string" }
                        },
                        "required": ["pattern", "replacement"]
                    }
                },
                "remove_regex_patterns": { "type": "array", "items": { "type": "string" } },
                "add_blocklist": { "type": "array", "items": { "type": "string" } },
                "remove_blocklist": { "type": "array", "items": { "type": "string" } }
            }),
            &[],
        ),
        tool_def(
            "restore_vocab_backup",
            "Restore vocab.json from the 1-generation vocab.prev.json backup created before the last save, and force-reload the running GUI.",
            json!({}),
            &[],
        ),
        tool_def(
            "test_vocab",
            "Preview how the current vocabulary rules and spoken version normalizer post-process an input string, including a matched_rules trace.",
            json!({
                "text": { "type": "string", "description": "Sample raw ASR text to test." }
            }),
            &["text"],
        ),
        tool_def(
            "get_history",
            "Read recent lines from history.log with optional filtering.",
            json!({
                "limit": { "type": "integer", "description": "Maximum number of trailing lines to return (default: 20, max: 200)." },
                "only_transcriptions": { "type": "boolean", "description": "When true, return only OK (...) transcription lines." },
                "query": { "type": "string", "description": "Optional case-insensitive substring filter." }
            }),
            &[],
        ),
        tool_def(
            "paste_text",
            "Paste text into the last external foreground window via the elevated running GUI (handles UIPI + clipboard restore).",
            json!({
                "text": { "type": "string", "description": "Text to paste." },
                "restore_clipboard": { "type": "boolean", "description": "Override restore_clipboard setting." }
            }),
            &["text"],
        ),
        tool_def(
            "launch_gui",
            "Launch CodeVoiceInput-Rust GUI (code-voice-input.exe) with Windows UAC elevation (runas) if not already running.",
            json!({}),
            &[],
        ),
    ]
}

fn apply_config_patch_local(cfg: &mut AppConfig, patch: &Value) -> Result<(), String> {
    let Some(obj) = patch.as_object() else {
        return Err("arguments must be a JSON object".to_string());
    };
    if let Some(v) = obj.get("left_handed").and_then(|v| v.as_bool()) {
        cfg.left_handed = v;
        if !obj.contains_key("hotkey") {
            cfg.hotkey = if v { "rctrl".to_string() } else { "lctrl".to_string() };
        }
    }
    if let Some(v) = obj.get("hotkey").and_then(|v| v.as_str()) {
        let hk = v.trim().to_ascii_lowercase();
        cfg.hotkey = hk.clone();
        if !obj.contains_key("left_handed") {
            if hk == "rctrl" {
                cfg.left_handed = true;
            } else if hk == "lctrl" {
                cfg.left_handed = false;
            }
        }
    }
    if let Some(v) = obj.get("input_mode").and_then(|v| v.as_str()) {
        cfg.input_mode = v.trim().to_ascii_lowercase();
    }
    if let Some(v) = obj.get("swallow_hotkey").and_then(|v| v.as_bool()) {
        cfg.swallow_hotkey = v;
    }
    if let Some(v) = obj.get("auto_paste").and_then(|v| v.as_bool()) {
        cfg.auto_paste = v;
    }
    if let Some(v) = obj.get("restore_clipboard").and_then(|v| v.as_bool()) {
        cfg.restore_clipboard = v;
    }
    if let Some(v) = obj.get("sound_effects").and_then(|v| v.as_bool()) {
        cfg.sound_effects = v;
    }
    if let Some(v) = obj.get("show_hud").and_then(|v| v.as_bool()) {
        cfg.show_hud = v;
    }
    if let Some(v) = obj.get("minimize_to_tray").and_then(|v| v.as_bool()) {
        cfg.minimize_to_tray = v;
    }
    if let Some(v) = obj.get("vad_enabled").and_then(|v| v.as_bool()) {
        cfg.vad_enabled = v;
    }
    if let Some(v) = obj.get("vad_threshold").and_then(|v| v.as_f64()) {
        cfg.vad_threshold = v.clamp(0.05, 0.95);
    }
    if let Some(v) = obj.get("auto_stop_silence_ms").and_then(|v| v.as_u64()) {
        cfg.auto_stop_silence_ms = v;
    }
    if let Some(v) = obj.get("max_record_seconds").and_then(|v| v.as_u64()) {
        cfg.max_record_seconds = v;
    }
    if let Some(v) = obj.get("auto_unload_seconds").and_then(|v| v.as_u64()) {
        cfg.auto_unload_seconds = v;
    }
    if let Some(v) = obj.get("selected_model_id").and_then(|v| v.as_str()) {
        cfg.selected_model_id = v.trim().to_string();
    }
    if let Some(v) = obj.get("language").and_then(|v| v.as_str()) {
        cfg.language = v.trim().to_string();
    }
    if let Some(v) = obj.get("keywords_alpha").and_then(|v| v.as_f64()) {
        cfg.keywords_alpha = v.clamp(0.0, 10.0);
    }
    if let Some(v) = obj.get("keywords_guard").and_then(|v| v.as_bool()) {
        cfg.keywords_guard = v;
    }
    if let Some(v) = obj.get("auto_scan_enabled").and_then(|v| v.as_bool()) {
        cfg.auto_scan_enabled = v;
    }
    if let Some(arr) = obj.get("auto_scan_dirs").and_then(|v| v.as_array()) {
        cfg.auto_scan_dirs = arr
            .iter()
            .filter_map(|x| x.as_str().map(|s| s.to_string()))
            .collect();
    }
    Ok(())
}

fn ipc_or_err(root: &Path, op: &str, params: Value, timeout: Duration) -> Result<Value, String> {
    match ipc::send_request(root, op, params, timeout) {
        Ok(v) => Ok(v),
        Err(IpcClientError::NotRunning) => {
            Err("CodeVoiceInput GUI is not running. Call launch_gui first or start code-voice-input.exe.".to_string())
        }
        Err(IpcClientError::Error(e)) => Err(e),
    }
}

fn call_tool(root: &Path, name: &str, args: &Value) -> Result<Value, String> {
    match name {
        "get_status" => match ipc::send_request(root, "get_status", json!({}), Duration::from_secs(3)) {
            Ok(v) => Ok(v),
            Err(IpcClientError::NotRunning) => {
                let cfg = config::load_or_create_config(&root.join("config.json"));
                let models_dir = root.join("models");
                let has_vad = speech_asr::find_vad_file(&models_dir).is_some();
                Ok(json!({
                    "running": false,
                    "mode": "standalone",
                    "selected_model_id": cfg.selected_model_id,
                    "hotkey": cfg.hotkey,
                    "left_handed": cfg.left_handed,
                    "input_mode": cfg.input_mode,
                    "vad_file_present": has_vad,
                }))
            }
            Err(IpcClientError::Error(e)) => Err(e),
        },
        "list_models" => {
            let cfg = config::load_or_create_config(&root.join("config.json"));
            let models_dir = root.join("models");
            let live = ipc::send_request(root, "get_status", json!({}), Duration::from_secs(2)).ok();
            let active_id = live
                .as_ref()
                .and_then(|v| v.get("active_model_id"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let active_device = live
                .as_ref()
                .and_then(|v| v.get("active_device"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let items: Vec<Value> = MODEL_CATALOG
                .iter()
                .map(|m| {
                    let file = speech_asr::resolve_model_file(&models_dir, m, &cfg.model_paths);
                    let is_loaded = active_id.as_deref() == Some(m.id);
                    json!({
                        "id": m.id,
                        "label": m.label,
                        "size": m.size_label,
                        "languages": m.languages,
                        "supports_prompt": m.supports_prompt,
                        "supports_keywords": m.supports_keywords,
                        "prefer_cpu": m.prefer_cpu,
                        "downloaded": file.is_some(),
                        "path": file.map(|p| p.to_string_lossy().to_string()),
                        "selected": cfg.selected_model_id == m.id,
                        "loaded": is_loaded,
                        "active_device": if is_loaded { active_device.clone() } else { None },
                    })
                })
                .collect();
            Ok(json!({
                "gui_running": live.is_some(),
                "active_model_id": active_id,
                "active_device": active_device,
                "models": items,
                "silero_vad_present": speech_asr::find_vad_file(&models_dir).is_some(),
            }))
        }
        "load_model" => {
            let model_id = args
                .get("model_id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "missing required parameter: model_id".to_string())?;
            ipc_or_err(root, "load_model", json!({ "model_id": model_id }), Duration::from_secs(90))
        }
        "unload_model" => ipc_or_err(root, "unload_model", json!({}), Duration::from_secs(15)),
        "start_recording" => ipc_or_err(root, "start_recording", json!({}), Duration::from_secs(10)),
        "stop_recording" => {
            let wait = args.get("wait").and_then(|v| v.as_bool()).unwrap_or(true);
            ipc_or_err(root, "stop_recording", json!({ "wait": wait }), Duration::from_secs(95))
        }
        "cancel_recording" => ipc_or_err(root, "cancel_recording", json!({}), Duration::from_secs(10)),
        "transcribe_wav" => {
            let wav_str = args
                .get("wav_path")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "missing required parameter: wav_path".to_string())?;
            let wav_path = Path::new(wav_str);
            if !wav_path.is_file() {
                return Err(format!("WAV file not found: {wav_str}"));
            }
            let cfg = config::load_or_create_config(&root.join("config.json"));
            let model_id = args
                .get("model_id")
                .and_then(|v| v.as_str())
                .unwrap_or(&cfg.selected_model_id)
                .to_string();
            let use_vad = args.get("use_vad").and_then(|v| v.as_bool()).unwrap_or(cfg.vad_enabled);
            let entry = speech_asr::find_catalog_entry(&model_id)
                .ok_or_else(|| format!("unknown model_id: {model_id}"))?;
            let model_path = speech_asr::resolve_model_file(&root.join("models"), entry, &cfg.model_paths)
                .ok_or_else(|| format!("model not downloaded locally: {model_id}"))?;

            let (raw_samples, dur) = audio_in::load_wav_mono_16k(wav_path)?;
            let vocab = VocabManager::load_or_create(
                &root.join("vocab.json"),
                cfg.auto_scan_enabled,
                &cfg.auto_scan_dirs,
            );
            let mut engine = SpeechAsrEngine::new(root)?;
            let device = engine.load_model(&model_id, &model_path, &cfg.device)?;

            let (speech_audio, vad_regions) = if use_vad && engine.has_vad() {
                match engine.filter_audio_with_vad(&raw_samples, SAMPLE_RATE as i32, cfg.vad_threshold, 120) {
                    Ok((filtered, regions)) => (filtered, Some(regions)),
                    Err(_) => (
                        audio_in::trim_silence(&raw_samples, SAMPLE_RATE, cfg.silence_rms_threshold),
                        None,
                    ),
                }
            } else {
                (
                    audio_in::trim_silence(&raw_samples, SAMPLE_RATE, cfg.silence_rms_threshold),
                    None,
                )
            };

            if speech_audio.is_empty() || vad_regions == Some(0) {
                engine.unload_model();
                return Ok(json!({
                    "model_id": model_id,
                    "device": device,
                    "audio_sec": dur,
                    "vad_regions": vad_regions,
                    "raw_text": "",
                    "text": "",
                }));
            }

            let prompt = vocab.build_prompt();
            let keywords = vocab.build_keywords();
            let out = engine.transcribe(
                &speech_audio,
                SAMPLE_RATE as i32,
                &cfg.language,
                &prompt,
                &keywords,
                cfg.keywords_alpha,
                cfg.keywords_guard,
            )?;
            let final_text = vocab.postprocess(&out.text);
            engine.unload_model();
            Ok(json!({
                "model_id": model_id,
                "device": device,
                "audio_sec": dur,
                "infer_ms": out.infer_ms,
                "vad_regions": vad_regions,
                "used_prompt": out.used_prompt,
                "used_keywords": out.used_keywords,
                "raw_text": out.text,
                "text": final_text,
            }))
        }
        "get_config" => {
            let cfg = config::load_or_create_config(&root.join("config.json"));
            serde_json::to_value(&cfg).map_err(|e| format!("failed to serialize config: {e}"))
        }
        "update_config" => match ipc::send_request(root, "update_config", args.clone(), Duration::from_secs(10)) {
            Ok(v) => Ok(v),
            Err(IpcClientError::NotRunning) => {
                let path = root.join("config.json");
                let mut cfg = config::load_or_create_config(&path);
                apply_config_patch_local(&mut cfg, args)?;
                config::save_config(&path, &cfg)?;
                serde_json::to_value(&cfg).map_err(|e| format!("failed to serialize config: {e}"))
            }
            Err(IpcClientError::Error(e)) => Err(e),
        },
        "rescan_dirs" => {
            let standalone = |note: Option<&str>| {
                let cfg = config::load_or_create_config(&root.join("config.json"));
                let mgr = VocabManager::load_or_create(
                    &root.join("vocab.json"),
                    cfg.auto_scan_enabled,
                    &cfg.auto_scan_dirs,
                );
                let mut val = json!({
                    "gui_synced": false,
                    "auto_scan_enabled": cfg.auto_scan_enabled,
                    "auto_scan_dirs": cfg.auto_scan_dirs,
                    "scanned_repos_count": mgr.scanned_repos.len(),
                    "scanned_repos": mgr.scanned_repos,
                });
                if let Some(msg) = note {
                    if let Some(obj) = val.as_object_mut() {
                        obj.insert("note".to_string(), json!(msg));
                    }
                }
                Ok(val)
            };
            match ipc::send_request(root, "rescan_dirs", json!({}), Duration::from_secs(15)) {
                Ok(v) => Ok(v),
                Err(IpcClientError::NotRunning) => standalone(None),
                Err(IpcClientError::Error(e)) if e.contains("unknown IPC op: rescan_dirs") => {
                    standalone(Some(
                        "Running GUI is an older binary without rescan_dirs IPC; restart GUI to apply live.",
                    ))
                }
                Err(IpcClientError::Error(e)) => Err(e),
            }
        }
        "get_vocab" => {
            let mgr = VocabManager::load_or_create(&root.join("vocab.json"), false, &[]);
            let active_used = mgr.active_prompt_terms().len();
            let truncated = mgr.truncated_prompt_terms().len();
            let totals = json!({
                "prompt_terms": mgr.data.initial_prompt_terms.len(),
                "prompt_term_limit": DEFAULT_PROMPT_TERM_LIMIT,
                "active_prompt_terms_used": active_used,
                "prompt_terms_truncated": truncated,
                "extra_hotwords": mgr.data.extra_hotwords.len(),
                "replacements": mgr.data.replacements.len(),
                "regex_rules": mgr.data.regex_replacements.len(),
                "blocklist": mgr.data.hallucination_blocklist.len(),
                "has_backup": mgr.has_backup(),
            });
            if let Some(q) = args.get("query").and_then(|v| v.as_str()).map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty()) {
                let prompt_terms: Vec<&String> = mgr
                    .data
                    .initial_prompt_terms
                    .iter()
                    .filter(|t| t.to_ascii_lowercase().contains(&q))
                    .collect();
                let extra_hotwords: Vec<&String> = mgr
                    .data
                    .extra_hotwords
                    .iter()
                    .filter(|t| t.to_ascii_lowercase().contains(&q))
                    .collect();
                let mut replacements = Map::new();
                for (k, v) in &mgr.data.replacements {
                    if k.to_ascii_lowercase().contains(&q) || v.to_ascii_lowercase().contains(&q) {
                        replacements.insert(k.clone(), json!(v));
                    }
                }
                let regex_replacements: Vec<Value> = mgr
                    .data
                    .regex_replacements
                    .iter()
                    .filter(|r| {
                        r.pattern.to_ascii_lowercase().contains(&q)
                            || r.replacement.to_ascii_lowercase().contains(&q)
                    })
                    .filter_map(|r| serde_json::to_value(r).ok())
                    .collect();
                let hallucination_blocklist: Vec<&String> = mgr
                    .data
                    .hallucination_blocklist
                    .iter()
                    .filter(|t| t.to_ascii_lowercase().contains(&q))
                    .collect();
                Ok(json!({
                    "query": q,
                    "totals": totals,
                    "initial_prompt_terms": prompt_terms,
                    "extra_hotwords": extra_hotwords,
                    "replacements": replacements,
                    "regex_replacements": regex_replacements,
                    "hallucination_blocklist": hallucination_blocklist,
                }))
            } else {
                let mut val = serde_json::to_value(&mgr.data).map_err(|e| format!("failed to serialize vocab: {e}"))?;
                if let Some(obj) = val.as_object_mut() {
                    obj.insert("totals".to_string(), totals);
                }
                Ok(val)
            }
        }
        "edit_vocab" => {
            // Collect & validate all regex rules BEFORE mutating or saving vocab.json.
            let mut pending_rules: Vec<RegexRule> = Vec::new();
            let parse_rule = |rule: &Map<String, Value>| -> Result<RegexRule, String> {
                let pattern = rule
                    .get("pattern")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "regex rule missing pattern".to_string())?
                    .to_string();
                let replacement = rule
                    .get("replacement")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "regex rule missing replacement".to_string())?
                    .to_string();
                let flags = rule
                    .get("flags")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let ci = flags.to_ascii_lowercase().contains('i');
                regex::RegexBuilder::new(&pattern)
                    .case_insensitive(ci)
                    .build()
                    .map_err(|e| format!("invalid regex pattern {pattern:?}: {e}"))?;
                Ok(RegexRule {
                    pattern,
                    replacement,
                    flags,
                })
            };
            if let Some(rule) = args.get("add_regex_rule").and_then(|v| v.as_object()) {
                pending_rules.push(parse_rule(rule)?);
            }
            if let Some(arr) = args.get("add_regex_rules").and_then(|v| v.as_array()) {
                for item in arr {
                    let obj = item
                        .as_object()
                        .ok_or_else(|| "each item in add_regex_rules must be an object".to_string())?;
                    pending_rules.push(parse_rule(obj)?);
                }
            }

            let path = root.join("vocab.json");
            let mut mgr = VocabManager::load_or_create(&path, false, &[]);
            let promote_to_front = args
                .get("promote_to_front")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            if let Some(arr) = args.get("add_prompt_terms").and_then(|v| v.as_array()) {
                let mut new_terms: Vec<String> = Vec::new();
                for item in arr.iter().filter_map(|x| x.as_str()) {
                    let t = item.trim();
                    if !t.is_empty() && !new_terms.iter().any(|e| e == t) {
                        new_terms.push(t.to_string());
                    }
                }
                if !new_terms.is_empty() {
                    if promote_to_front {
                        mgr.data
                            .initial_prompt_terms
                            .retain(|e| !new_terms.iter().any(|n| n == e));
                        new_terms.append(&mut mgr.data.initial_prompt_terms);
                        mgr.data.initial_prompt_terms = new_terms;
                    } else {
                        for t in new_terms {
                            if !mgr.data.initial_prompt_terms.iter().any(|e| e == &t) {
                                mgr.data.initial_prompt_terms.push(t);
                            }
                        }
                    }
                }
            }
            if let Some(arr) = args.get("remove_prompt_terms").and_then(|v| v.as_array()) {
                let rem: Vec<String> = arr.iter().filter_map(|x| x.as_str().map(|s| s.trim().to_string())).collect();
                mgr.data.initial_prompt_terms.retain(|e| !rem.contains(e));
            }
            if let Some(arr) = args.get("add_extra_hotwords").and_then(|v| v.as_array()) {
                for item in arr.iter().filter_map(|x| x.as_str()) {
                    let t = item.trim();
                    if !t.is_empty() && !mgr.data.extra_hotwords.iter().any(|e| e == t) {
                        mgr.data.extra_hotwords.push(t.to_string());
                    }
                }
            }
            if let Some(arr) = args.get("remove_extra_hotwords").and_then(|v| v.as_array()) {
                let rem: Vec<String> = arr.iter().filter_map(|x| x.as_str().map(|s| s.trim().to_string())).collect();
                mgr.data.extra_hotwords.retain(|e| !rem.contains(e));
            }
            if let Some(map) = args.get("add_replacements").and_then(|v| v.as_object()) {
                for (k, v) in map {
                    if let Some(dst) = v.as_str() {
                        mgr.data.replacements.insert(k.clone(), dst.to_string());
                    }
                }
            }
            if let Some(arr) = args.get("remove_replacements").and_then(|v| v.as_array()) {
                for item in arr.iter().filter_map(|x| x.as_str()) {
                    mgr.data.replacements.remove(item);
                }
            }
            if let Some(arr) = args.get("remove_regex_patterns").and_then(|v| v.as_array()) {
                let rem: Vec<String> = arr.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect();
                mgr.data.regex_replacements.retain(|r| !rem.contains(&r.pattern));
            }
            // Upsert regex rules by (pattern, flags) to prevent duplicates.
            for new_rule in pending_rules {
                if let Some(existing) = mgr
                    .data
                    .regex_replacements
                    .iter_mut()
                    .find(|r| r.pattern == new_rule.pattern && r.flags == new_rule.flags)
                {
                    existing.replacement = new_rule.replacement;
                } else {
                    mgr.data.regex_replacements.push(new_rule);
                }
            }
            if let Some(arr) = args.get("add_blocklist").and_then(|v| v.as_array()) {
                for item in arr.iter().filter_map(|x| x.as_str()) {
                    let t = item.trim();
                    if !t.is_empty() && !mgr.data.hallucination_blocklist.iter().any(|e| e == t) {
                        mgr.data.hallucination_blocklist.push(t.to_string());
                    }
                }
            }
            if let Some(arr) = args.get("remove_blocklist").and_then(|v| v.as_array()) {
                let rem: Vec<String> = arr.iter().filter_map(|x| x.as_str().map(|s| s.trim().to_string())).collect();
                mgr.data.hallucination_blocklist.retain(|e| !rem.contains(e));
            }

            mgr.rebuild_cache();
            mgr.save()?;
            let gui_reloaded = ipc::send_request(root, "reload_vocab", json!({}), Duration::from_secs(5))
                .ok()
                .is_some();
            let active_used = mgr.active_prompt_terms().len();
            let truncated = mgr.truncated_prompt_terms().len();
            let mut res = json!({
                "saved": true,
                "gui_reloaded": gui_reloaded,
                "backup_saved": mgr.has_backup(),
                "prompt_terms": mgr.data.initial_prompt_terms.len(),
                "prompt_term_limit": DEFAULT_PROMPT_TERM_LIMIT,
                "active_prompt_terms_used": active_used,
                "prompt_terms_truncated": truncated,
                "extra_hotwords": mgr.data.extra_hotwords.len(),
                "replacements": mgr.data.replacements.len(),
                "regex_rules": mgr.data.regex_replacements.len(),
                "blocklist": mgr.data.hallucination_blocklist.len(),
            });
            if truncated > 0 {
                if let Some(obj) = res.as_object_mut() {
                    obj.insert(
                        "prompt_truncation_warning".to_string(),
                        json!(format!(
                            "Only the first {DEFAULT_PROMPT_TERM_LIMIT} initial_prompt_terms are sent in the ASR prompt; {truncated} trailing terms remain active in keywords hotword boosting."
                        )),
                    );
                }
            }
            Ok(res)
        }
        "restore_vocab_backup" => {
            let mut mgr = VocabManager::load_or_create(&root.join("vocab.json"), false, &[]);
            if !mgr.restore_backup()? {
                return Err(format!(
                    "No backup file found at {}",
                    mgr.backup_path().display()
                ));
            }
            let gui_reloaded = ipc::send_request(root, "reload_vocab", json!({}), Duration::from_secs(5))
                .ok()
                .is_some();
            Ok(json!({
                "restored": true,
                "gui_reloaded": gui_reloaded,
                "backup_path": mgr.backup_path().to_string_lossy(),
                "prompt_terms": mgr.data.initial_prompt_terms.len(),
                "extra_hotwords": mgr.data.extra_hotwords.len(),
                "replacements": mgr.data.replacements.len(),
                "regex_rules": mgr.data.regex_replacements.len(),
                "blocklist": mgr.data.hallucination_blocklist.len(),
            }))
        }
        "test_vocab" => {
            let text = args
                .get("text")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "missing required parameter: text".to_string())?;
            let mgr = VocabManager::load_or_create(&root.join("vocab.json"), false, &[]);
            let (output, matched_rules) = mgr.postprocess_with_trace(text);
            Ok(json!({
                "input": text,
                "output": output,
                "changed": output != text.trim(),
                "matched_rules": matched_rules,
            }))
        }
        "get_history" => {
            let limit = args
                .get("limit")
                .and_then(|v| v.as_u64())
                .unwrap_or(20)
                .clamp(1, 200) as usize;
            let only_tx = args
                .get("only_transcriptions")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let query = args
                .get("query")
                .and_then(|v| v.as_str())
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty());
            let log_path = root.join("history.log");
            let all_lines: Vec<String> = fs::read_to_string(&log_path)
                .map(|s| s.lines().map(|l| l.to_string()).collect())
                .unwrap_or_default();
            let filtered: Vec<String> = all_lines
                .iter()
                .filter(|l| {
                    if only_tx && !l.contains("] OK (") {
                        return false;
                    }
                    if let Some(q) = &query {
                        if !l.to_ascii_lowercase().contains(q) {
                            return false;
                        }
                    }
                    true
                })
                .cloned()
                .collect();
            let start = filtered.len().saturating_sub(limit);
            Ok(json!({
                "total_lines": all_lines.len(),
                "matched_lines": filtered.len(),
                "lines": filtered[start..].to_vec(),
            }))
        }
        "paste_text" => {
            let text = args
                .get("text")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "missing required parameter: text".to_string())?;
            let mut params = Map::new();
            params.insert("text".to_string(), json!(text));
            if let Some(rc) = args.get("restore_clipboard").and_then(|v| v.as_bool()) {
                params.insert("restore_clipboard".to_string(), json!(rc));
            }
            ipc_or_err(root, "paste_text", Value::Object(params), Duration::from_secs(15))
        }
        "launch_gui" => {
            if let Ok(status) = ipc::send_request(root, "get_status", json!({}), Duration::from_secs(2)) {
                return Ok(json!({ "launched": false, "already_running": true, "status": status }));
            }
            let exe = root.join("code-voice-input.exe");
            if !exe.is_file() {
                return Err(format!("GUI executable not found: {}", exe.display()));
            }
            win32_io::launch_elevated_exe(&exe, root)?;
            Ok(json!({ "launched": true, "already_running": false, "uac_prompted": true }))
        }
        other => Err(format!("unknown tool: {other}")),
    }
}

fn handle_jsonrpc(root: &Path, req: &Value) -> Option<Value> {
    let method = req.get("method").and_then(|v| v.as_str()).unwrap_or("");
    let id = req.get("id").cloned();
    // Notifications have no `id` and expect no response.
    id.as_ref()?;

    let params = req.get("params").cloned().unwrap_or_else(|| json!({}));
    let response = match method {
        "initialize" => {
            let protocol = params
                .get("protocolVersion")
                .and_then(|v| v.as_str())
                .unwrap_or("2024-11-05");
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "protocolVersion": protocol,
                    "capabilities": {
                        "tools": {}
                    },
                    "serverInfo": {
                        "name": SERVER_NAME,
                        "version": SERVER_VERSION
                    }
                }
            })
        }
        "ping" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {}
        }),
        "tools/list" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "tools": list_tools()
            }
        }),
        "tools/call" => {
            let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            match call_tool(root, name, &args) {
                Ok(val) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "content": [{
                            "type": "text",
                            "text": serde_json::to_string_pretty(&val).unwrap_or_else(|_| val.to_string())
                        }],
                        "isError": false
                    }
                }),
                Err(err) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "content": [{
                            "type": "text",
                            "text": err
                        }],
                        "isError": true
                    }
                }),
            }
        }
        _ => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {
                "code": -32601,
                "message": format!("Method not found: {method}")
            }
        }),
    };
    Some(response)
}

fn run_self_test(root: &Path) -> i32 {
    let mut ok = true;
    let init = handle_jsonrpc(
        root,
        &json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2024-11-05" } }),
    )
    .expect("initialize response");
    let init_ok = init["result"]["serverInfo"]["name"] == SERVER_NAME;
    println!("[{}] initialize :: {:?}", if init_ok { "PASS" } else { "FAIL" }, init["result"]["serverInfo"]);
    ok &= init_ok;

    let tools_resp = handle_jsonrpc(
        root,
        &json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {} }),
    )
    .expect("tools/list response");
    let tools_arr = tools_resp["result"]["tools"].as_array();
    let tools_count = tools_arr.map(|a| a.len()).unwrap_or(0);
    let tools_ok = tools_count == 18;
    println!("[{}] tools/list :: count={tools_count}", if tools_ok { "PASS" } else { "FAIL" });
    ok &= tools_ok;

    let update_cfg_schema_ok = tools_arr
        .and_then(|arr| arr.iter().find(|t| t["name"] == "update_config"))
        .map(|t| {
            let props = &t["inputSchema"]["properties"];
            props.get("auto_scan_dirs").is_some() && props.get("auto_scan_enabled").is_some()
        })
        .unwrap_or(false);
    println!(
        "[{}] update_config schema auto_scan :: ok={update_cfg_schema_ok}",
        if update_cfg_schema_ok { "PASS" } else { "FAIL" }
    );
    ok &= update_cfg_schema_ok;

    for (idx, (name, args)) in [
        ("get_status", json!({})),
        ("list_models", json!({})),
        ("get_config", json!({})),
        ("get_vocab", json!({ "query": "nunchaku" })),
        ("test_vocab", json!({ "text": "縫着とピングとlead meと左聞き" })),
        ("test_vocab", json!({ "text": "四点二点一ポストスリー" })),
        ("test_vocab", json!({ "text": "一点だけ確認" })),
        ("test_vocab", json!({ "text": "零点零零一二五とゼロ点八七五と三百二十五" })),
        ("test_vocab", json!({ "text": "八百屋と万死と零点を取った" })),
        ("get_history", json!({ "limit": 5, "only_transcriptions": true })),
        ("rescan_dirs", json!({})),
    ]
    .into_iter()
    .enumerate()
    {
        let resp = handle_jsonrpc(
            root,
            &json!({
                "jsonrpc": "2.0",
                "id": 10 + idx,
                "method": "tools/call",
                "params": { "name": name, "arguments": args }
            }),
        )
        .expect("tool response");
        let is_err = resp["result"]["isError"].as_bool().unwrap_or(true);
        let text = resp["result"]["content"][0]["text"].as_str().unwrap_or("");
        let extra_ok = if idx == 4 {
            text.contains("Nunchaku")
                && text.contains("PNG")
                && text.contains("README")
                && text.contains("左利き")
                && text.contains("matched_rules")
        } else if idx == 5 {
            text.contains("4.2.1.post3") && text.contains("matched_rules")
        } else if idx == 6 || idx == 8 {
            text.contains(r#""changed": false"#)
        } else if idx == 7 {
            text.contains("0.00125")
                && text.contains("0.875")
                && text.contains("325")
                && text.contains("spoken_version")
                && text.contains("kanji_number")
        } else if name == "get_vocab" {
            text.contains("totals")
                && text.contains("prompt_term_limit")
                && text.contains("active_prompt_terms_used")
        } else if name == "rescan_dirs" {
            text.contains("scanned_repos_count")
        } else {
            true
        };
        let passed = !is_err && extra_ok;
        println!(
            "[{}] tools/call {name} (#{idx}) :: isError={is_err}, len={}",
            if passed { "PASS" } else { "FAIL" },
            text.len()
        );
        ok &= passed;
    }

    // Invalid regex must be rejected before modifying vocab.json
    let bad_re = handle_jsonrpc(
        root,
        &json!({
            "jsonrpc": "2.0",
            "id": 99,
            "method": "tools/call",
            "params": {
                "name": "edit_vocab",
                "arguments": {
                    "add_regex_rules": [{ "pattern": "([unclosed", "replacement": "x" }]
                }
            }
        }),
    )
    .expect("bad regex response");
    let bad_re_ok = bad_re["result"]["isError"].as_bool().unwrap_or(false)
        && bad_re["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or("")
            .contains("invalid regex");
    println!("[{}] edit_vocab invalid regex rejected :: ok={bad_re_ok}", if bad_re_ok { "PASS" } else { "FAIL" });
    ok &= bad_re_ok;

    if ok {
        println!("\nALL MCP SELF-TEST CHECKS PASSED");
        0
    } else {
        eprintln!("\nMCP SELF-TEST FAILED");
        1
    }
}

fn main() {
    let root = app_root();
    if std::env::args().any(|a| a == "--self-test") {
        std::process::exit(run_self_test(&root));
    }

    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = stdout.lock();
    for line_res in stdin.lock().lines() {
        let Ok(line) = line_res else {
            break;
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let req = match serde_json::from_str::<Value>(trimmed) {
            Ok(v) => v,
            Err(err) => {
                let err_resp = json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": {
                        "code": -32700,
                        "message": format!("Parse error: {err}")
                    }
                });
                let _ = writeln!(out, "{err_resp}");
                let _ = out.flush();
                continue;
            }
        };
        if let Some(resp) = handle_jsonrpc(&root, &req) {
            if writeln!(out, "{resp}").is_err() || out.flush().is_err() {
                break;
            }
        }
    }
}
