use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui;

use crate::audio_in::{self, AudioRecorder, SAMPLE_RATE};
use crate::config::{self, AppConfig};
use crate::hud::{FloatingHud, HudState};
use crate::speech_asr::{
    find_catalog_entry, pull_model, resolve_model_file, resolve_speech_runtime, DeviceInfo,
    RuntimeBackend, SpeechAsrEngine, MODEL_CATALOG,
};
use crate::vocab::VocabManager;
use crate::win32_io::{self, GlobalHotkeyHook, HotkeyEvent};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Main,
    ModelGpu,
    Vocab,
    History,
}

#[derive(Debug, Clone)]
pub struct HistoryEntry {
    pub timestamp: String,
    pub model_id: String,
    pub audio_sec: f32,
    pub infer_ms: f64,
    pub raw_text: String,
    pub final_text: String,
    pub pasted: bool,
}

enum WorkerCmd {
    ToggleRecord,
    StartRecord,
    StopRecord,
    CancelRecord,
    LoadModel(String),
    UnloadModel,
    PullModel(String),
    UpdateConfig(AppConfig),
    UpdateVocab(crate::vocab::VocabData),
    RescanDirs,
    Shutdown,
}

#[derive(Clone)]
struct SharedUiState {
    status: String, // "loading" | "unloaded" | "ready" | "recording" | "transcribing" | "downloading"
    backend_badge: String,
    library_version: String,
    devices: Vec<DeviceInfo>,
    active_model_id: Option<String>,
    active_device: Option<String>,
    model_caps: (bool, bool, bool), // (lang, prompt, keywords)
    vad_available: bool,
    last_vad_regions: Option<usize>,
    target_window_title: String,
    last_target_hwnd: usize,
    last_text: String,
    last_raw: String,
    last_audio_sec: f32,
    last_infer_ms: f64,
    last_used_prompt: bool,
    last_used_keywords: bool,
    last_error: String,
    download_status: String,
    downloading_model: Option<String>,
    scanned_repos_count: usize,
    model_paths: BTreeMap<String, String>,
    history: Vec<HistoryEntry>,
}

fn append_history_log(path: &PathBuf, line: &str) {
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "[{}] {}", win32_io::local_timestamp(), line);
    }
}

fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "zen_maru_medium".to_string(),
        egui::FontData::from_static(include_bytes!("../assets/fonts/ZenMaruGothic-Medium.ttf")).into(),
    );
    fonts.font_data.insert(
        "zen_maru_bold".to_string(),
        egui::FontData::from_static(include_bytes!("../assets/fonts/ZenMaruGothic-Bold.ttf")).into(),
    );
    fonts
        .families
        .entry(egui::FontFamily::Proportional)
        .or_default()
        .insert(0, "zen_maru_medium".to_string());
    fonts
        .families
        .entry(egui::FontFamily::Monospace)
        .or_default()
        .push("zen_maru_medium".to_string());
    ctx.set_fonts(fonts);
}

fn apply_theme(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.window_fill = egui::Color32::from_rgb(18, 21, 28);
    v.panel_fill = egui::Color32::from_rgb(22, 26, 34);
    v.extreme_bg_color = egui::Color32::from_rgb(13, 16, 22);
    v.selection.bg_fill = egui::Color32::from_rgb(56, 122, 224);
    v.widgets.inactive.bg_fill = egui::Color32::from_rgb(35, 41, 54);
    v.widgets.hovered.bg_fill = egui::Color32::from_rgb(47, 55, 72);
    ctx.set_visuals(v);
}

fn status_display(status: &str) -> (&'static str, egui::Color32) {
    match status {
        "ready" => ("待機中", egui::Color32::from_rgb(46, 204, 113)),
        "recording" => ("録音中", egui::Color32::from_rgb(235, 87, 87)),
        "transcribing" => ("変換中", egui::Color32::from_rgb(242, 179, 56)),
        "loading" => ("モデル読込中", egui::Color32::from_rgb(90, 169, 250)),
        "downloading" => ("DL中", egui::Color32::from_rgb(155, 135, 245)),
        _ => ("未ロード", egui::Color32::from_rgb(140, 148, 160)),
    }
}

pub struct VoiceInputGui {
    root: PathBuf,
    config_path: PathBuf,
    vocab_path: PathBuf,
    history_log_path: PathBuf,
    cfg: AppConfig,
    vocab_editor: crate::vocab::VocabData,
    shared: Arc<Mutex<SharedUiState>>,
    cmd_tx: Sender<WorkerCmd>,
    hotkey_hook: Option<GlobalHotkeyHook>,
    live_rms: Arc<std::sync::atomic::AtomicU32>,
    waveform: Arc<Mutex<std::collections::VecDeque<f32>>>,
    mic_devices: Vec<(u32, String)>,
    tab: Tab,
    new_rep_from: String,
    new_rep_to: String,
    new_term: String,
    preview_input: String,
    preview_vocab: VocabManager,
    history_filter: String,
    toast_msg: String,
    toast_until: Option<Instant>,
    shutting_down: Arc<AtomicBool>,
}

impl VoiceInputGui {
    pub fn new(root: PathBuf, ctx: egui::Context) -> Self {
        let config_path = root.join("config.json");
        let vocab_path = root.join("vocab.json");
        let history_log_path = root.join("history.log");

        let cfg = config::load_or_create_config(&config_path);
        let vocab_mgr = VocabManager::load_or_create(&vocab_path, cfg.auto_scan_enabled, &cfg.auto_scan_dirs);
        let vocab_editor = vocab_mgr.data.clone();
        let mut preview_vocab = VocabManager::load_or_create(&vocab_path, false, &[]);
        preview_vocab.update_data(vocab_editor.clone());
        let scanned_count = vocab_mgr.scanned_repos.len();

        let runtime_preview: RuntimeBackend = resolve_speech_runtime(&root);
        let mic_devices = audio_in::list_input_devices();
        let recorder = AudioRecorder::new();
        let live_rms = Arc::clone(&recorder.live_rms);
        let waveform = Arc::clone(&recorder.waveform);

        let shared = Arc::new(Mutex::new(SharedUiState {
            status: "unloaded".to_string(),
            backend_badge: runtime_preview.badge_text(None),
            library_version: "loading...".to_string(),
            devices: Vec::new(),
            active_model_id: None,
            active_device: None,
            model_caps: (false, false, false),
            vad_available: false,
            last_vad_regions: None,
            target_window_title: String::new(),
            last_target_hwnd: 0,
            last_text: String::new(),
            last_raw: String::new(),
            last_audio_sec: 0.0,
            last_infer_ms: 0.0,
            last_used_prompt: false,
            last_used_keywords: false,
            last_error: String::new(),
            download_status: String::new(),
            downloading_model: None,
            scanned_repos_count: scanned_count,
            model_paths: cfg.model_paths.clone(),
            history: Vec::new(),
        }));

        let (cmd_tx, cmd_rx) = mpsc::channel::<WorkerCmd>();
        let (hk_tx, hk_rx) = mpsc::channel::<HotkeyEvent>();

        let hotkey_hook = GlobalHotkeyHook::start(
            &cfg.hotkey,
            &cfg.input_mode,
            cfg.swallow_hotkey,
            hk_tx,
        )
        .ok();

        let shutting_down = Arc::new(AtomicBool::new(false));

        {
            let cmd_tx_hk = cmd_tx.clone();
            let stop_hk = Arc::clone(&shutting_down);
            thread::Builder::new()
                .name("HotkeyForwarder".into())
                .spawn(move || {
                    while !stop_hk.load(Ordering::Relaxed) {
                        match hk_rx.recv_timeout(Duration::from_millis(200)) {
                            Ok(HotkeyEvent::Toggle) => {
                                let _ = cmd_tx_hk.send(WorkerCmd::ToggleRecord);
                            }
                            Ok(HotkeyEvent::Start) => {
                                let _ = cmd_tx_hk.send(WorkerCmd::StartRecord);
                            }
                            Ok(HotkeyEvent::Stop) => {
                                let _ = cmd_tx_hk.send(WorkerCmd::StopRecord);
                            }
                            Ok(HotkeyEvent::Cancel) => {
                                let _ = cmd_tx_hk.send(WorkerCmd::CancelRecord);
                            }
                            Err(mpsc::RecvTimeoutError::Timeout) => continue,
                            Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        }
                    }
                })
                .ok();
        }

        {
            let root_w = root.clone();
            let cfg_w = cfg.clone();
            let cfg_path_w = config_path.clone();
            let log_path_w = history_log_path.clone();
            let shared_w = Arc::clone(&shared);
            let ctx_w = ctx.clone();
            let stop_w = Arc::clone(&shutting_down);
            thread::Builder::new()
                .name("SpeechWorker".into())
                .spawn(move || {
                    worker_loop(
                        root_w,
                        cfg_w,
                        cfg_path_w,
                        log_path_w,
                        vocab_mgr,
                        recorder,
                        shared_w,
                        cmd_rx,
                        ctx_w,
                        stop_w,
                    );
                })
                .ok();
        }

        Self {
            root,
            config_path,
            vocab_path,
            history_log_path,
            cfg,
            vocab_editor,
            shared,
            cmd_tx,
            hotkey_hook,
            live_rms,
            waveform,
            mic_devices,
            tab: Tab::Main,
            new_rep_from: String::new(),
            new_rep_to: String::new(),
            new_term: String::new(),
            preview_input: "ラスト版を作って、救援イメージ ロラローダと縫着のパージキャッシュをギットハブにプッシュして".to_string(),
            preview_vocab,
            history_filter: String::new(),
            toast_msg: String::new(),
            toast_until: None,
            shutting_down,
        }
    }

    fn show_toast(&mut self, msg: impl Into<String>) {
        self.toast_msg = msg.into();
        self.toast_until = Some(Instant::now() + Duration::from_secs(3));
    }

    fn apply_config_change(&mut self) {
        let _ = config::save_config(&self.config_path, &self.cfg);
        if let Some(hook) = &self.hotkey_hook {
            hook.set_config(&self.cfg.hotkey, &self.cfg.input_mode, self.cfg.swallow_hotkey);
        }
        let _ = self.cmd_tx.send(WorkerCmd::UpdateConfig(self.cfg.clone()));
    }

    fn apply_vocab_change(&mut self) {
        self.preview_vocab.update_data(self.vocab_editor.clone());
        let _ = self.cmd_tx.send(WorkerCmd::UpdateVocab(self.vocab_editor.clone()));
        self.show_toast("辞書を保存して反映しました");
    }

    fn render_top_bar(&mut self, ui: &mut egui::Ui, snap: &SharedUiState) {
        let (label, color) = status_display(&snap.status);
        ui.horizontal(|ui| {
            ui.heading("CodeVoiceInput");
            ui.add_space(6.0);
            egui::Frame::NONE
                .fill(color.gamma_multiply(0.18))
                .stroke(egui::Stroke::new(1.0, color))
                .corner_radius(10.0)
                .inner_margin(egui::Margin::symmetric(10, 4))
                .show(ui, |ui| {
                    ui.colored_label(color, format!("● {label}"));
                });

            ui.add_space(4.0);
            egui::Frame::NONE
                .fill(egui::Color32::from_rgb(30, 44, 66))
                .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgb(70, 130, 220)))
                .corner_radius(10.0)
                .inner_margin(egui::Margin::symmetric(10, 4))
                .show(ui, |ui| {
                    ui.colored_label(egui::Color32::from_rgb(138, 192, 255), &snap.backend_badge);
                });

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if snap.active_model_id.is_some() {
                    if ui.button("VRAM 解放").clicked() {
                        let _ = self.cmd_tx.send(WorkerCmd::UnloadModel);
                    }
                } else if snap.status != "loading" && snap.status != "downloading" {
                    if ui.button("モデル読込").clicked() {
                        let _ = self
                            .cmd_tx
                            .send(WorkerCmd::LoadModel(self.cfg.selected_model_id.clone()));
                    }
                }
                let rec_btn_text = if snap.status == "recording" {
                    "■ 録音停止・自動入力"
                } else {
                    "● 録音開始"
                };
                if ui.button(rec_btn_text).clicked() {
                    let _ = self.cmd_tx.send(WorkerCmd::ToggleRecord);
                }
            });
        });

        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.tab, Tab::Main, "メイン");
            ui.selectable_value(&mut self.tab, Tab::ModelGpu, "モデル・GPU");
            ui.selectable_value(&mut self.tab, Tab::Vocab, "辞書・誤変換");
            ui.selectable_value(&mut self.tab, Tab::History, "履歴・ログ");
            if let Some(until) = self.toast_until {
                if Instant::now() < until {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.colored_label(egui::Color32::from_rgb(110, 231, 183), &self.toast_msg);
                    });
                }
            }
        });
    }

    fn render_main_tab(&mut self, ui: &mut egui::Ui, snap: &SharedUiState) {
        // Prominent dynamic usage banner + target window indicator
        let hk_name = win32_io::hotkey_label(&self.cfg.hotkey);
        let gesture = if self.cfg.input_mode.eq_ignore_ascii_case("push_to_talk") {
            format!("使い方: チャット欄をクリック → [{hk_name}] を押したまま話す → 離すと自動入力")
        } else if self.cfg.hotkey.eq_ignore_ascii_case("lctrl") {
            "使い方: チャット欄をクリック → [Left Ctrl] を少し長押しで録音開始（手を離してOK）→ もう一回押すと自動入力".to_string()
        } else {
            format!("使い方: チャット欄をクリック → [{hk_name}] で録音開始 → もう一回押すと自動入力")
        };
        let target_label = if snap.target_window_title.is_empty() {
            "入力先: (チャット欄をクリックすると自動検出)".to_string()
        } else {
            format!("入力先: {}", snap.target_window_title)
        };
        egui::Frame::NONE
            .fill(egui::Color32::from_rgb(24, 38, 56))
            .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgb(68, 128, 210)))
            .corner_radius(6.0)
            .inner_margin(egui::Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.colored_label(egui::Color32::from_rgb(190, 222, 255), gesture);
                ui.small(target_label);
            });
        ui.add_space(6.0);

        if !snap.last_error.is_empty() {
            egui::Frame::NONE
                .fill(egui::Color32::from_rgb(66, 28, 32))
                .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgb(235, 87, 87)))
                .corner_radius(6.0)
                .inner_margin(8.0)
                .show(ui, |ui| {
                    ui.colored_label(egui::Color32::from_rgb(255, 175, 175), &snap.last_error);
                });
            ui.add_space(6.0);
        }

        // Waveform / live level meter
        egui::Frame::group(ui.style()).show(ui, |ui| {
            let rms = f32::from_bits(self.live_rms.load(Ordering::Relaxed));
            ui.horizontal(|ui| {
                ui.strong("マイク入力レベル");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.monospace(format!("RMS {:.4}", rms));
                });
            });
            ui.add_space(4.0);
            let desired = egui::vec2(ui.available_width(), 56.0);
            let (rect, _) = ui.allocate_exact_size(desired, egui::Sense::hover());
            let painter = ui.painter();
            painter.rect_filled(rect, 6.0, egui::Color32::from_rgb(14, 17, 24));
            let bars: Vec<f32> = self
                .waveform
                .lock()
                .map(|w| w.iter().copied().collect())
                .unwrap_or_default();
            if !bars.is_empty() {
                let n = bars.len() as f32;
                let step = rect.width() / n;
                let bar_w = (step - 2.0).max(2.0);
                let active_color = if snap.status == "recording" {
                    egui::Color32::from_rgb(235, 87, 87)
                } else {
                    egui::Color32::from_rgb(76, 154, 255)
                };
                for (i, v) in bars.iter().enumerate() {
                    let h = (rect.height() - 10.0) * v.clamp(0.03, 1.0);
                    let x = rect.left() + i as f32 * step + 1.0;
                    let cy = rect.center().y;
                    let bar_rect = egui::Rect::from_min_max(
                        egui::pos2(x, cy - h * 0.5),
                        egui::pos2(x + bar_w, cy + h * 0.5),
                    );
                    painter.rect_filled(bar_rect, 2.0, active_color);
                }
            }
        });

        ui.add_space(8.0);

        // Hotkey & Behavior
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.strong("ホットキー & 動作設定");
            ui.add_space(4.0);
            let mut changed = false;
            ui.horizontal_wrapped(|ui| {
                ui.label("起動キー:");
                for (key, lbl) in [
                    ("lctrl", "Left Ctrl (長押し・推奨)"),
                    ("rctrl", "Right Ctrl (乗っ取り)"),
                    ("ctrl+shift+space", "Ctrl+Shift+Space"),
                    ("alt+space", "Alt+Space (乗っ取り)"),
                    ("f9", "F9"),
                ] {
                    if ui.radio_value(&mut self.cfg.hotkey, key.to_string(), lbl).clicked() {
                        changed = true;
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("入力方式:");
                if ui
                    .radio_value(&mut self.cfg.input_mode, "toggle".to_string(), "Toggle (長押し開始 / 再押し停止・推奨)")
                    .clicked()
                {
                    changed = true;
                }
                if ui
                    .radio_value(&mut self.cfg.input_mode, "push_to_talk".to_string(), "Push-to-Talk (ずっと長押し)")
                    .clicked()
                {
                    changed = true;
                }
            });
            ui.horizontal_wrapped(|ui| {
                changed |= ui
                    .checkbox(&mut self.cfg.show_hud, "フローティング HUD 表示")
                    .changed();
                changed |= ui
                    .checkbox(&mut self.cfg.swallow_hotkey, "他アプリへキーを渡さない (横取り)")
                    .changed();
                changed |= ui
                    .checkbox(&mut self.cfg.auto_paste, "自動で Ctrl+V 貼り付け")
                    .changed();
                changed |= ui
                    .checkbox(&mut self.cfg.restore_clipboard, "クリップボードを復元")
                    .changed();
                changed |= ui.checkbox(&mut self.cfg.sound_effects, "効果音").changed();
            });
            ui.horizontal(|ui| {
                ui.label("Toggle 無音自動停止 (0=無効):");
                let mut ms = self.cfg.auto_stop_silence_ms as i64;
                if ui.add(egui::DragValue::new(&mut ms).range(0..=10000).suffix(" ms")).changed() {
                    self.cfg.auto_stop_silence_ms = ms.max(0) as u64;
                    changed = true;
                }
            });
            if self.hotkey_hook.is_none() {
                ui.colored_label(
                    egui::Color32::from_rgb(242, 179, 56),
                    "警告: WH_KEYBOARD_LL グローバルフックの登録に失敗しました。",
                );
            }
            if changed {
                self.apply_config_change();
            }
        });

        ui.add_space(8.0);

        // Latest transcription result
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.strong("最新の認識結果");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if snap.last_audio_sec > 0.0 || snap.last_infer_ms > 0.0 {
                        let hints = match (snap.last_used_prompt, snap.last_used_keywords) {
                            (true, true) => "Prompt+Keywords",
                            (true, false) => "Prompt",
                            (false, true) => "Keywords",
                            _ => "なし",
                        };
                        let vad_s = match snap.last_vad_regions {
                            Some(n) => format!(" | VAD {n}区間"),
                            None => String::new(),
                        };
                        ui.small(format!(
                            "音声 {:.2}s | GPU推論 {:.0}ms | ヒント: {}{}",
                            snap.last_audio_sec, snap.last_infer_ms, hints, vad_s
                        ));
                    }
                });
            });
            ui.add_space(4.0);
            let mut text = snap.last_text.clone();
            ui.add(
                egui::TextEdit::multiline(&mut text)
                    .desired_rows(4)
                    .desired_width(f32::INFINITY)
                    .hint_text("チャット欄をクリック → [Left Ctrl] を少し長押しで開始 → もう一回押すと自動入力されます。"),
            );
            if !snap.last_raw.is_empty() && snap.last_raw != snap.last_text {
                ui.small(format!("変換前 (RAW): {}", snap.last_raw));
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui.button("コピー").clicked() && !snap.last_text.is_empty() {
                    if win32_io::set_clipboard_text(&snap.last_text) {
                        self.show_toast("クリップボードへコピーしました");
                    }
                }
                if ui.button("入力先へ再貼り付け (Ctrl+V)").clicked() && !snap.last_text.is_empty() {
                    let t = snap.last_text.clone();
                    let hwnd = snap.last_target_hwnd;
                    let restore = self.cfg.restore_clipboard;
                    let pd = self.cfg.paste_delay_ms;
                    let rd = self.cfg.restore_clipboard_delay_ms;
                    thread::spawn(move || {
                        win32_io::paste_text_to_target(&t, hwnd, restore, pd, rd);
                    });
                    self.show_toast("入力先ウィンドウへ貼り付けました");
                }
                if ui.button("フォルダを開く").clicked() {
                    win32_io::open_path_in_shell(&self.root);
                }
            });
        });
    }

    fn render_model_gpu_tab(&mut self, ui: &mut egui::Ui, snap: &SharedUiState) {
        egui::ScrollArea::vertical().show(ui, |ui| {
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.strong(format!("推論バックエンド (speech.cpp {})", snap.library_version));
                ui.add_space(4.0);
                ui.label(format!("アクティブ構成: {}", snap.backend_badge));
                for d in &snap.devices {
                    ui.small(format!(
                        "• {} [{}] — {} ({:.1} GB / 空き {:.1} GB)",
                        d.name,
                        d.kind,
                        d.description,
                        d.total_bytes as f64 / 1e9,
                        d.free_bytes as f64 / 1e9
                    ));
                }
            });

            if !snap.download_status.is_empty() {
                ui.add_space(6.0);
                ui.colored_label(
                    egui::Color32::from_rgb(155, 135, 245),
                    format!("ダウンロード: {}", snap.download_status),
                );
            }

            ui.add_space(8.0);
            ui.strong("ASR モデル一覧 (GGUF / FlashAttention 対応)");
            ui.add_space(4.0);

            let models_dir = self.root.join("models");
            for entry in MODEL_CATALOG {
                let local_file = resolve_model_file(&models_dir, entry, &snap.model_paths);
                let is_active = snap.active_model_id.as_deref() == Some(entry.id);
                let is_downloading = snap.downloading_model.as_deref() == Some(entry.id);

                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.strong(entry.label);
                        ui.small(format!("({})", entry.size_label));
                        if entry.supports_prompt {
                            ui.colored_label(egui::Color32::from_rgb(90, 169, 250), "[Prompt]");
                        }
                        if entry.supports_keywords {
                            ui.colored_label(egui::Color32::from_rgb(110, 231, 183), "[Keywords 直接ブースト]");
                        }
                        if is_active {
                            ui.colored_label(egui::Color32::from_rgb(46, 204, 113), "● 読込中");
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if local_file.is_some() {
                                if !is_active {
                                    if ui.button("選択してロード").clicked() {
                                        self.cfg.selected_model_id = entry.id.to_string();
                                        self.apply_config_change();
                                        let _ = self.cmd_tx.send(WorkerCmd::LoadModel(entry.id.to_string()));
                                    }
                                } else {
                                    ui.label("使用中");
                                }
                            } else if is_downloading {
                                ui.label("DL中...");
                            } else if ui.button("ダウンロード").clicked() {
                                let _ = self.cmd_tx.send(WorkerCmd::PullModel(entry.id.to_string()));
                            }
                        });
                    });
                    ui.small(format!("{} — 言語: {}", entry.description, entry.languages));
                });
                ui.add_space(4.0);
            }

            ui.add_space(8.0);
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.strong("音声入力・VRAM 設定");
                ui.add_space(4.0);
                let mut changed = false;

                ui.horizontal(|ui| {
                    ui.label("マイク:");
                    let current_mic = self.cfg.mic_device.clone().unwrap_or_default();
                    let selected_label = if current_mic.is_empty() {
                        "既定のマイク".to_string()
                    } else {
                        current_mic.clone()
                    };
                    egui::ComboBox::from_id_salt("mic_select")
                        .selected_text(selected_label)
                        .show_ui(ui, |ui| {
                            if ui
                                .selectable_label(self.cfg.mic_device.is_none(), "既定のマイク")
                                .clicked()
                            {
                                self.cfg.mic_device = None;
                                changed = true;
                            }
                            for (_id, name) in &self.mic_devices {
                                let sel = self.cfg.mic_device.as_deref() == Some(name.as_str());
                                if ui.selectable_label(sel, name).clicked() {
                                    self.cfg.mic_device = Some(name.clone());
                                    changed = true;
                                }
                            }
                        });
                    if ui.button("再取得").clicked() {
                        self.mic_devices = audio_in::list_input_devices();
                    }
                });

                ui.horizontal(|ui| {
                    ui.label("認識言語:");
                    for (code, lbl) in [("ja", "日本語 (ja)"), ("auto", "自動 (auto)"), ("en", "英語 (en)")] {
                        if ui.radio_value(&mut self.cfg.language, code.to_string(), lbl).clicked() {
                            changed = true;
                        }
                    }
                });

                ui.horizontal(|ui| {
                    let vad_status = if snap.vad_available {
                        "Silero VAD v6.2 (CPU · VRAM 0): 有効"
                    } else {
                        "Silero VAD v6.2: 未配置 (RMS トリミングで動作)"
                    };
                    ui.small(vad_status);
                });

                changed |= ui
                    .checkbox(&mut self.cfg.vad_enabled, "Silero VAD を使用 (無音・打鍵音カット)")
                    .changed();

                ui.horizontal(|ui| {
                    ui.label("VAD しきい値:");
                    changed |= ui
                        .add(egui::Slider::new(&mut self.cfg.vad_threshold, 0.10..=0.90))
                        .changed();
                });

                ui.horizontal(|ui| {
                    ui.label("Keywords 強度 (alpha):");
                    changed |= ui
                        .add(egui::Slider::new(&mut self.cfg.keywords_alpha, 0.0..=4.0))
                        .changed();
                });

                changed |= ui
                    .checkbox(&mut self.cfg.keywords_guard, "Keywords 誤爆防止ガード (keywords_guard)")
                    .changed();

                ui.horizontal(|ui| {
                    ui.label("最短録音秒数:");
                    changed |= ui
                        .add(egui::Slider::new(&mut self.cfg.min_duration_sec, 0.1..=1.5).suffix(" s"))
                        .changed();
                });

                ui.horizontal(|ui| {
                    ui.label("無音判定 RMS:");
                    changed |= ui
                        .add(egui::Slider::new(&mut self.cfg.silence_rms_threshold, 0.0..=0.01))
                        .changed();
                });

                ui.horizontal(|ui| {
                    ui.label("クリップボード復元遅延:");
                    let mut rms_ms = self.cfg.restore_clipboard_delay_ms as i64;
                    if ui.add(egui::DragValue::new(&mut rms_ms).range(100..=2000).suffix(" ms")).changed() {
                        self.cfg.restore_clipboard_delay_ms = rms_ms.max(100) as u64;
                        changed = true;
                    }
                });

                ui.horizontal(|ui| {
                    ui.label("無操作時の自動 VRAM 解放 (0=無効):");
                    let mut secs = self.cfg.auto_unload_seconds as i64;
                    if ui
                        .add(egui::DragValue::new(&mut secs).range(0..=7200).suffix(" 秒"))
                        .changed()
                    {
                        self.cfg.auto_unload_seconds = secs.max(0) as u64;
                        changed = true;
                    }
                });

                changed |= ui
                    .checkbox(&mut self.cfg.preload_model, "起動時にモデルを自動ロード")
                    .changed();

                if changed {
                    self.apply_config_change();
                }
            });
        });
    }

    fn render_vocab_tab(&mut self, ui: &mut egui::Ui, snap: &SharedUiState) {
        egui::ScrollArea::vertical().show(ui, |ui| {
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.strong("誤変換テストプレビュー");
                ui.add(egui::TextEdit::singleline(&mut self.preview_input).desired_width(f32::INFINITY));
                let out = self.preview_vocab.postprocess(&self.preview_input);
                ui.colored_label(egui::Color32::from_rgb(110, 231, 183), format!("→ {out}"));
            });

            ui.add_space(8.0);

            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.strong(format!("誤変換の置換ルール ({} 件)", self.vocab_editor.replacements.len()));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("vocab.json を開く").clicked() {
                            win32_io::open_path_in_shell(&self.vocab_path);
                        }
                    });
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.new_rep_from).hint_text("誤変換 (例: 縫着)").desired_width(180.0));
                    ui.label("→");
                    ui.add(egui::TextEdit::singleline(&mut self.new_rep_to).hint_text("正しい表記 (例: Nunchaku)").desired_width(180.0));
                    if ui.button("追加 & 保存").clicked() {
                        let k = self.new_rep_from.trim().to_string();
                        let v = self.new_rep_to.trim().to_string();
                        if !k.is_empty() && !v.is_empty() {
                            self.vocab_editor.replacements.insert(k, v);
                            self.new_rep_from.clear();
                            self.new_rep_to.clear();
                            self.apply_vocab_change();
                        }
                    }
                });
                ui.add_space(4.0);
                let mut remove_key: Option<String> = None;
                egui::Grid::new("rep_grid").striped(true).show(ui, |ui| {
                    for (k, v) in &self.vocab_editor.replacements {
                        ui.label(k);
                        ui.label("→");
                        ui.monospace(v);
                        if ui.small_button("削除").clicked() {
                            remove_key = Some(k.clone());
                        }
                        ui.end_row();
                    }
                });
                if let Some(k) = remove_key {
                    self.vocab_editor.replacements.remove(&k);
                    self.apply_vocab_change();
                }
            });

            ui.add_space(8.0);

            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.strong(format!(
                    "技術用語ヒント (prompt: {} 件 / 自動スキャンリポジトリ: {} 件)",
                    self.vocab_editor.initial_prompt_terms.len(),
                    snap.scanned_repos_count
                ));
                ui.horizontal(|ui| {
                    let changed = ui
                        .checkbox(&mut self.cfg.auto_scan_enabled, "リポジトリフォルダを自動スキャン (config.json)")
                        .changed();
                    if ui.button("再スキャン").clicked() {
                        let _ = self.cmd_tx.send(WorkerCmd::RescanDirs);
                        self.show_toast("リポジトリを再スキャンしました");
                    }
                    if changed {
                        self.apply_config_change();
                        let _ = self.cmd_tx.send(WorkerCmd::RescanDirs);
                    }
                });
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.new_term).hint_text("用語を追加 (例: MyCustomNode)").desired_width(240.0));
                    if ui.button("追加 & 保存").clicked() {
                        let t = self.new_term.trim().to_string();
                        if !t.is_empty() && !self.vocab_editor.initial_prompt_terms.contains(&t) {
                            self.vocab_editor.initial_prompt_terms.push(t);
                            self.new_term.clear();
                            self.apply_vocab_change();
                        }
                    }
                });
                ui.add_space(4.0);
                let mut remove_idx: Option<usize> = None;
                ui.horizontal_wrapped(|ui| {
                    for (i, term) in self.vocab_editor.initial_prompt_terms.iter().enumerate() {
                        ui.horizontal(|ui| {
                            ui.small(term);
                            if ui.small_button("×").clicked() {
                                remove_idx = Some(i);
                            }
                        });
                    }
                });
                if let Some(i) = remove_idx {
                    self.vocab_editor.initial_prompt_terms.remove(i);
                    self.apply_vocab_change();
                }
            });
        });
    }

    fn render_history_tab(&mut self, ui: &mut egui::Ui, snap: &SharedUiState) {
        ui.horizontal(|ui| {
            ui.label("検索:");
            ui.add(egui::TextEdit::singleline(&mut self.history_filter).desired_width(240.0));
            if ui.button("history.log を開く").clicked() {
                if !self.history_log_path.exists() {
                    let _ = fs::write(&self.history_log_path, "");
                }
                win32_io::open_path_in_shell(&self.history_log_path);
            }
            if ui.button("表示クリア").clicked() {
                if let Ok(mut st) = self.shared.lock() {
                    st.history.clear();
                }
            }
        });
        ui.add_space(6.0);
        let filter = self.history_filter.trim().to_ascii_lowercase();
        egui::ScrollArea::vertical().show(ui, |ui| {
            for entry in snap.history.iter().rev() {
                if !filter.is_empty()
                    && !entry.final_text.to_ascii_lowercase().contains(&filter)
                    && !entry.raw_text.to_ascii_lowercase().contains(&filter)
                {
                    continue;
                }
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.small(format!(
                            "{} | {} | {:.2}s → {:.0}ms | paste={}",
                            entry.timestamp, entry.model_id, entry.audio_sec, entry.infer_ms, entry.pasted
                        ));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("コピー").clicked() {
                                if win32_io::set_clipboard_text(&entry.final_text) {
                                    self.show_toast("コピーしました");
                                }
                            }
                        });
                    });
                    ui.label(&entry.final_text);
                    if entry.raw_text != entry.final_text {
                        ui.small(format!("RAW: {}", entry.raw_text));
                    }
                });
                ui.add_space(4.0);
            }
            if snap.history.is_empty() {
                ui.weak("まだ認識履歴はありません。");
            }
        });
    }
}

impl eframe::App for VoiceInputGui {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let snap = self
            .shared
            .lock()
            .map(|s| s.clone())
            .unwrap_or_else(|_| SharedUiState {
                status: "unloaded".to_string(),
                backend_badge: String::new(),
                library_version: String::new(),
                devices: Vec::new(),
                active_model_id: None,
                active_device: None,
                model_caps: (false, false, false),
                vad_available: false,
                last_vad_regions: None,
                target_window_title: String::new(),
                last_target_hwnd: 0,
                last_text: String::new(),
                last_raw: String::new(),
                last_audio_sec: 0.0,
                last_infer_ms: 0.0,
                last_used_prompt: false,
                last_used_keywords: false,
                last_error: "state lock error".to_string(),
                download_status: String::new(),
                downloading_model: None,
                scanned_repos_count: 0,
                model_paths: BTreeMap::new(),
                history: Vec::new(),
            });

        if snap.status == "recording" {
            ctx.request_repaint_after(Duration::from_millis(33));
        } else if snap.status == "loading" || snap.status == "transcribing" || snap.status == "downloading" {
            ctx.request_repaint_after(Duration::from_millis(120));
        }

        egui::Panel::top("top_bar").show(ui, |ui| {
            self.render_top_bar(ui, &snap);
        });
        egui::CentralPanel::default().show(ui, |ui| match self.tab {
            Tab::Main => self.render_main_tab(ui, &snap),
            Tab::ModelGpu => self.render_model_gpu_tab(ui, &snap),
            Tab::Vocab => self.render_vocab_tab(ui, &snap),
            Tab::History => self.render_history_tab(ui, &snap),
        });
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.shutting_down.store(true, Ordering::Relaxed);
        if let Some(hook) = &mut self.hotkey_hook {
            hook.stop();
        }
        let _ = self.cmd_tx.send(WorkerCmd::Shutdown);
    }
}

#[allow(clippy::too_many_arguments)]
fn worker_loop(
    root: PathBuf,
    mut cfg: AppConfig,
    cfg_path: PathBuf,
    log_path: PathBuf,
    mut vocab: VocabManager,
    mut recorder: AudioRecorder,
    shared: Arc<Mutex<SharedUiState>>,
    rx: Receiver<WorkerCmd>,
    ctx: egui::Context,
    shutting_down: Arc<AtomicBool>,
) {
    let hud = FloatingHud::start().ok();
    let models_dir = root.join("models");
    let mut engine = match SpeechAsrEngine::new(&root) {
        Ok(e) => {
            if let Ok(mut st) = shared.lock() {
                st.library_version = e.library_version.clone();
                st.devices = e.devices.clone();
                st.backend_badge = e.backend.badge_text(None);
                st.vad_available = e.has_vad();
                st.last_error.clear();
            }
            append_history_log(
                &log_path,
                &format!(
                    "Engine initialized: speech.cpp {} | {} | SileroVAD={}",
                    e.library_version,
                    e.backend.badge_text(None),
                    e.has_vad()
                ),
            );
            Some(e)
        }
        Err(err) => {
            if let Ok(mut st) = shared.lock() {
                st.last_error = err.clone();
                st.status = "unloaded".to_string();
            }
            append_history_log(&log_path, &format!("ERROR engine init: {err}"));
            None
        }
    };
    ctx.request_repaint();

    let mut last_activity = Instant::now();
    let mut last_external_hwnd: usize = win32_io::current_external_foreground_hwnd().unwrap_or(0);
    let mut record_started_at: Option<Instant> = None;
    let mut speech_detected = false;
    let mut silence_since: Option<Instant> = None;

    let refresh_target_window = |last_external_hwnd: &mut usize, shared: &Arc<Mutex<SharedUiState>>| {
        if let Some(hwnd) = win32_io::current_external_foreground_hwnd() {
            if hwnd != *last_external_hwnd {
                *last_external_hwnd = hwnd;
                let title = win32_io::window_title(hwnd);
                if let Ok(mut st) = shared.lock() {
                    st.last_target_hwnd = hwnd;
                    st.target_window_title = title;
                }
            }
        }
    };
    refresh_target_window(&mut last_external_hwnd, &shared);

    let load_selected = |engine: &mut Option<SpeechAsrEngine>,
                         cfg: &AppConfig,
                         model_id: &str,
                         shared: &Arc<Mutex<SharedUiState>>,
                         log_path: &PathBuf,
                         ctx: &egui::Context| {
        let Some(eng) = engine.as_mut() else {
            return;
        };
        let Some(entry) = find_catalog_entry(model_id) else {
            if let Ok(mut st) = shared.lock() {
                st.last_error = format!("未知のモデル ID: {model_id}");
            }
            ctx.request_repaint();
            return;
        };
        let Some(model_path) = resolve_model_file(&models_dir, entry, &cfg.model_paths) else {
            if let Ok(mut st) = shared.lock() {
                st.status = "unloaded".to_string();
                st.last_error = format!("モデル {} がローカルにありません。「モデル・GPU」タブからダウンロードしてください。", entry.label);
            }
            ctx.request_repaint();
            return;
        };
        if let Ok(mut st) = shared.lock() {
            st.status = "loading".to_string();
            st.last_error.clear();
        }
        ctx.request_repaint();
        match eng.load_model(model_id, &model_path, &cfg.device) {
            Ok(dev) => {
                let caps = eng.loaded_capabilities();
                let badge = eng.backend.badge_text(Some(&dev));
                if let Ok(mut st) = shared.lock() {
                    st.status = "ready".to_string();
                    st.active_model_id = Some(model_id.to_string());
                    st.active_device = Some(dev.clone());
                    st.model_caps = caps;
                    st.backend_badge = badge.clone();
                }
                append_history_log(&log_path, &format!("Loaded model {model_id} on {badge}"));
            }
            Err(e) => {
                if let Ok(mut st) = shared.lock() {
                    st.status = "unloaded".to_string();
                    st.last_error = format!("モデル読込エラー: {e}");
                }
                append_history_log(&log_path, &format!("ERROR loading {model_id}: {e}"));
                win32_io::play_cue("error", cfg.sound_effects);
            }
        }
        ctx.request_repaint();
    };

    if cfg.preload_model && engine.is_some() {
        load_selected(&mut engine, &cfg, &cfg.selected_model_id, &shared, &log_path, &ctx);
        last_activity = Instant::now();
    }

    let handle_start = |recorder: &mut AudioRecorder,
                        cfg: &AppConfig,
                        shared: &Arc<Mutex<SharedUiState>>,
                        ctx: &egui::Context,
                        hud: &Option<FloatingHud>,
                        record_started_at: &mut Option<Instant>,
                        speech_detected: &mut bool,
                        silence_since: &mut Option<Instant>| {
        if recorder.is_recording() {
            return;
        }
        match recorder.start(cfg.mic_device.as_deref()) {
            Ok(()) => {
                win32_io::set_recording_state(true);
                *record_started_at = Some(Instant::now());
                *speech_detected = false;
                *silence_since = None;
                if let Ok(mut st) = shared.lock() {
                    st.status = "recording".to_string();
                    st.last_error.clear();
                }
                if cfg.show_hud {
                    if let Some(h) = hud {
                        let hint = if cfg.input_mode.eq_ignore_ascii_case("push_to_talk") {
                            "離すと自動入力"
                        } else if cfg.hotkey.eq_ignore_ascii_case("lctrl") {
                            "左Ctrlで停止"
                        } else {
                            "停止で自動入力"
                        };
                        h.update(HudState::Recording {
                            rms: 0.0,
                            elapsed_sec: 0.0,
                            hint: hint.to_string(),
                        });
                    }
                }
                win32_io::play_cue("start", cfg.sound_effects);
            }
            Err(e) => {
                if let Ok(mut st) = shared.lock() {
                    st.last_error = format!("マイク起動エラー: {e}");
                }
                if cfg.show_hud {
                    if let Some(h) = hud {
                        h.update(HudState::Notice {
                            text: "マイク起動に失敗しました".to_string(),
                            is_error: true,
                        });
                    }
                }
                win32_io::play_cue("error", cfg.sound_effects);
            }
        }
        ctx.request_repaint();
    };

    let finish_recording = |recorder: &mut AudioRecorder,
                            engine: &mut Option<SpeechAsrEngine>,
                            cfg: &AppConfig,
                            vocab: &mut VocabManager,
                            shared: &Arc<Mutex<SharedUiState>>,
                            log_path: &PathBuf,
                            ctx: &egui::Context,
                            hud: &Option<FloatingHud>,
                            target_hwnd: usize,
                            record_started_at: &mut Option<Instant>,
                            speech_detected: &mut bool,
                            silence_since: &mut Option<Instant>| {
        if !recorder.is_recording() {
            return;
        }
        let (raw_samples, dur, rms) = recorder.stop();
        win32_io::set_recording_state(false);
        *record_started_at = None;
        *speech_detected = false;
        *silence_since = None;
        win32_io::play_cue("stop", cfg.sound_effects);

        if dur < cfg.min_duration_sec || rms < cfg.silence_rms_threshold {
            if let Ok(mut st) = shared.lock() {
                st.status = if engine.as_ref().map(|e| e.is_loaded()).unwrap_or(false) {
                    "ready".to_string()
                } else {
                    "unloaded".to_string()
                };
            }
            if cfg.show_hud {
                if let Some(h) = hud {
                    if dur >= cfg.min_duration_sec {
                        h.update(HudState::Notice {
                            text: "音声が小さすぎます — マイクを確認".to_string(),
                            is_error: false,
                        });
                    } else {
                        h.hide();
                    }
                }
            }
            win32_io::play_cue("empty", cfg.sound_effects);
            append_history_log(log_path, &format!("Skipped short/silent audio (dur={dur:.2}s, rms={rms:.6})"));
            ctx.request_repaint();
            return;
        }

        if !engine.as_ref().map(|e| e.is_loaded()).unwrap_or(false) {
            load_selected(engine, cfg, &cfg.selected_model_id, shared, log_path, ctx);
        }

        let Some(eng) = engine.as_mut().filter(|e| e.is_loaded()) else {
            if let Some(h) = hud {
                h.hide();
            }
            ctx.request_repaint();
            return;
        };

        if let Ok(mut st) = shared.lock() {
            st.status = "transcribing".to_string();
        }
        if cfg.show_hud {
            if let Some(h) = hud {
                h.update(HudState::Transcribing);
            }
        }
        ctx.request_repaint();

        vocab.reload_if_changed();
        let (speech_audio, vad_regions): (Vec<f32>, Option<usize>) = if cfg.vad_enabled && eng.has_vad() {
            match eng.filter_audio_with_vad(&raw_samples, SAMPLE_RATE as i32, cfg.vad_threshold, 120) {
                Ok((filtered, regions)) => {
                    if regions == 0 || filtered.is_empty() {
                        if let Ok(mut st) = shared.lock() {
                            st.status = "ready".to_string();
                            st.last_vad_regions = Some(0);
                        }
                        if cfg.show_hud {
                            if let Some(h) = hud {
                                h.update(HudState::Notice {
                                    text: "音声区間なし (Silero VAD)".to_string(),
                                    is_error: false,
                                });
                            }
                        }
                        win32_io::play_cue("empty", cfg.sound_effects);
                        append_history_log(log_path, "Skipped by Silero VAD (0 speech regions)");
                        ctx.request_repaint();
                        return;
                    }
                    (filtered, Some(regions))
                }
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
        let prompt = vocab.build_prompt();
        let keywords = vocab.build_keywords();
        match eng.transcribe(
            &speech_audio,
            SAMPLE_RATE as i32,
            &cfg.language,
            &prompt,
            &keywords,
            cfg.keywords_alpha,
            cfg.keywords_guard,
        ) {
            Ok(out) => {
                let final_text = vocab.postprocess(&out.text);
                let pasted = if !final_text.is_empty() && cfg.auto_paste {
                    win32_io::paste_text_to_target(
                        &final_text,
                        target_hwnd,
                        cfg.restore_clipboard,
                        cfg.paste_delay_ms,
                        cfg.restore_clipboard_delay_ms,
                    )
                } else {
                    false
                };

                if final_text.is_empty() {
                    win32_io::play_cue("empty", cfg.sound_effects);
                    if cfg.show_hud {
                        if let Some(h) = hud {
                            h.update(HudState::Notice {
                                text: "音声を認識できませんでした".to_string(),
                                is_error: false,
                            });
                        }
                    }
                } else {
                    win32_io::play_cue(if pasted || !cfg.auto_paste { "done" } else { "error" }, cfg.sound_effects);
                    if cfg.show_hud {
                        if let Some(h) = hud {
                            let preview: String = final_text.chars().take(24).collect();
                            h.update(HudState::Done { preview });
                        }
                    }
                }

                let entry = HistoryEntry {
                    timestamp: win32_io::local_timestamp(),
                    model_id: cfg.selected_model_id.clone(),
                    audio_sec: dur,
                    infer_ms: out.infer_ms,
                    raw_text: out.text.clone(),
                    final_text: final_text.clone(),
                    pasted,
                };
                if let Ok(mut st) = shared.lock() {
                    st.status = "ready".to_string();
                    st.last_raw = out.text.clone();
                    st.last_text = final_text.clone();
                    st.last_audio_sec = dur;
                    st.last_infer_ms = out.infer_ms;
                    st.last_used_prompt = out.used_prompt;
                    st.last_used_keywords = out.used_keywords;
                    st.last_vad_regions = vad_regions;
                    if !final_text.is_empty() {
                        st.history.push(entry);
                        if st.history.len() > 200 {
                            st.history.remove(0);
                        }
                    }
                }
                let vad_log = match vad_regions {
                    Some(n) => format!(", vad={n}"),
                    None => String::new(),
                };
                append_history_log(
                    log_path,
                    &format!(
                        "OK ({dur:.2}s, {:.0}ms, paste={pasted}, target=0x{target_hwnd:x}{vad_log}): {final_text}",
                        out.infer_ms
                    ),
                );
            }
            Err(e) => {
                if let Ok(mut st) = shared.lock() {
                    st.status = "ready".to_string();
                    st.last_error = format!("推論エラー: {e}");
                }
                if cfg.show_hud {
                    if let Some(h) = hud {
                        h.update(HudState::Notice {
                            text: "GPU 変換エラーが発生しました".to_string(),
                            is_error: true,
                        });
                    }
                }
                win32_io::play_cue("error", cfg.sound_effects);
                append_history_log(log_path, &format!("ERROR transcribe: {e}"));
            }
        }
        ctx.request_repaint();
    };

    while !shutting_down.load(Ordering::Relaxed) {
        let timeout = if recorder.is_recording() {
            Duration::from_millis(60)
        } else {
            Duration::from_millis(200)
        };

        match rx.recv_timeout(timeout) {
            Ok(WorkerCmd::Shutdown) => break,
            Ok(WorkerCmd::UpdateConfig(new_cfg)) => {
                cfg = new_cfg;
                if !cfg.show_hud {
                    if let Some(h) = &hud {
                        h.hide();
                    }
                }
            }
            Ok(WorkerCmd::UpdateVocab(new_data)) => {
                vocab.update_data(new_data);
                if let Err(e) = vocab.save() {
                    if let Ok(mut st) = shared.lock() {
                        st.last_error = format!("辞書保存エラー: {e}");
                    }
                }
                ctx.request_repaint();
            }
            Ok(WorkerCmd::RescanDirs) => {
                if cfg.auto_scan_enabled {
                    vocab.rescan_dirs(&cfg.auto_scan_dirs);
                } else {
                    vocab.scanned_repos.clear();
                }
                if let Ok(mut st) = shared.lock() {
                    st.scanned_repos_count = vocab.scanned_repos.len();
                }
                ctx.request_repaint();
            }
            Ok(WorkerCmd::LoadModel(id)) => {
                load_selected(&mut engine, &cfg, &id, &shared, &log_path, &ctx);
                last_activity = Instant::now();
            }
            Ok(WorkerCmd::UnloadModel) => {
                if !recorder.is_recording() {
                    if let Some(eng) = engine.as_mut() {
                        eng.unload_model();
                        let badge = eng.backend.badge_text(None);
                        if let Ok(mut st) = shared.lock() {
                            st.status = "unloaded".to_string();
                            st.active_model_id = None;
                            st.active_device = None;
                            st.model_caps = (false, false, false);
                            st.backend_badge = badge;
                        }
                        append_history_log(&log_path, "Model unloaded (VRAM freed)");
                        ctx.request_repaint();
                    }
                }
            }
            Ok(WorkerCmd::PullModel(model_id)) => {
                let Some(speech_exe) = engine.as_ref().map(|e| e.backend.dir.join("speech.exe")) else {
                    continue;
                };
                if let Ok(mut st) = shared.lock() {
                    st.status = "downloading".to_string();
                    st.downloading_model = Some(model_id.clone());
                    st.download_status = format!("{model_id} を取得中...");
                    st.last_error.clear();
                }
                ctx.request_repaint();

                let shared_dl = Arc::clone(&shared);
                let ctx_dl = ctx.clone();
                let res = pull_model(&speech_exe, &models_dir, &model_id, move |line| {
                    if let Ok(mut st) = shared_dl.lock() {
                        st.download_status = line;
                    }
                    ctx_dl.request_repaint();
                });

                match res {
                    Ok(path) => {
                        cfg.model_paths.insert(model_id.clone(), path.to_string_lossy().to_string());
                        cfg.selected_model_id = model_id.clone();
                        let _ = config::save_config(&cfg_path, &cfg);
                        if let Ok(mut st) = shared.lock() {
                            st.model_paths = cfg.model_paths.clone();
                            st.downloading_model = None;
                            st.download_status = format!("完了: {model_id}");
                        }
                        append_history_log(&log_path, &format!("Downloaded model {model_id} -> {}", path.display()));
                        load_selected(&mut engine, &cfg, &model_id, &shared, &log_path, &ctx);
                    }
                    Err(err) => {
                        if let Ok(mut st) = shared.lock() {
                            st.downloading_model = None;
                            st.download_status.clear();
                            st.status = if engine.as_ref().map(|e| e.is_loaded()).unwrap_or(false) {
                                "ready".to_string()
                            } else {
                                "unloaded".to_string()
                            };
                            st.last_error = format!("DLエラー: {err}");
                        }
                        append_history_log(&log_path, &format!("ERROR downloading {model_id}: {err}"));
                    }
                }
                last_activity = Instant::now();
                ctx.request_repaint();
            }
            Ok(WorkerCmd::StartRecord) => {
                refresh_target_window(&mut last_external_hwnd, &shared);
                handle_start(
                    &mut recorder,
                    &cfg,
                    &shared,
                    &ctx,
                    &hud,
                    &mut record_started_at,
                    &mut speech_detected,
                    &mut silence_since,
                );
                last_activity = Instant::now();
            }
            Ok(WorkerCmd::ToggleRecord) => {
                if !recorder.is_recording() {
                    refresh_target_window(&mut last_external_hwnd, &shared);
                    handle_start(
                        &mut recorder,
                        &cfg,
                        &shared,
                        &ctx,
                        &hud,
                        &mut record_started_at,
                        &mut speech_detected,
                        &mut silence_since,
                    );
                } else {
                    finish_recording(
                        &mut recorder,
                        &mut engine,
                        &cfg,
                        &mut vocab,
                        &shared,
                        &log_path,
                        &ctx,
                        &hud,
                        last_external_hwnd,
                        &mut record_started_at,
                        &mut speech_detected,
                        &mut silence_since,
                    );
                }
                last_activity = Instant::now();
            }
            Ok(WorkerCmd::StopRecord) => {
                finish_recording(
                    &mut recorder,
                    &mut engine,
                    &cfg,
                    &mut vocab,
                    &shared,
                    &log_path,
                    &ctx,
                    &hud,
                    last_external_hwnd,
                    &mut record_started_at,
                    &mut speech_detected,
                    &mut silence_since,
                );
                last_activity = Instant::now();
            }
            Ok(WorkerCmd::CancelRecord) => {
                if recorder.is_recording() {
                    let _ = recorder.stop();
                    win32_io::set_recording_state(false);
                    record_started_at = None;
                    speech_detected = false;
                    silence_since = None;
                    if let Ok(mut st) = shared.lock() {
                        st.status = if engine.as_ref().map(|e| e.is_loaded()).unwrap_or(false) {
                            "ready".to_string()
                        } else {
                            "unloaded".to_string()
                        };
                    }
                    if let Some(h) = &hud {
                        h.hide();
                    }
                    ctx.request_repaint();
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if recorder.is_recording() {
                    let rms = recorder.current_rms();
                    let elapsed = record_started_at.map(|t| t.elapsed().as_secs_f32()).unwrap_or(0.0);

                    if cfg.show_hud {
                        if let Some(h) = &hud {
                            let hint = if cfg.input_mode.eq_ignore_ascii_case("push_to_talk") {
                                "離すと自動入力"
                            } else if cfg.hotkey.eq_ignore_ascii_case("lctrl") {
                                "左Ctrlで停止"
                            } else {
                                "停止で自動入力"
                            };
                            h.update(HudState::Recording {
                                rms,
                                elapsed_sec: elapsed,
                                hint: hint.to_string(),
                            });
                        }
                    }

                    // Safety cap
                    let should_cap = cfg.max_record_seconds > 0 && elapsed >= cfg.max_record_seconds as f32;

                    // Toggle-mode silence auto-stop
                    let mut should_auto_stop = false;
                    if !cfg.input_mode.eq_ignore_ascii_case("push_to_talk") && cfg.auto_stop_silence_ms > 0 {
                        let base = cfg.silence_rms_threshold.max(0.002);
                        if rms >= base * 3.0 {
                            speech_detected = true;
                            silence_since = None;
                        } else if speech_detected && rms < base * 1.5 {
                            let since = silence_since.get_or_insert_with(Instant::now);
                            if since.elapsed().as_millis() >= cfg.auto_stop_silence_ms as u128 {
                                should_auto_stop = true;
                            }
                        }
                    }

                    if should_cap || should_auto_stop {
                        finish_recording(
                            &mut recorder,
                            &mut engine,
                            &cfg,
                            &mut vocab,
                            &shared,
                            &log_path,
                            &ctx,
                            &hud,
                            last_external_hwnd,
                            &mut record_started_at,
                            &mut speech_detected,
                            &mut silence_since,
                        );
                        last_activity = Instant::now();
                    }
                } else {
                    refresh_target_window(&mut last_external_hwnd, &shared);
                    if cfg.auto_unload_seconds > 0 {
                        if let Some(eng) = engine.as_mut() {
                            if eng.is_loaded() && last_activity.elapsed().as_secs() >= cfg.auto_unload_seconds {
                                eng.unload_model();
                                let badge = eng.backend.badge_text(None);
                                if let Ok(mut st) = shared.lock() {
                                    st.status = "unloaded".to_string();
                                    st.active_model_id = None;
                                    st.active_device = None;
                                    st.model_caps = (false, false, false);
                                    st.backend_badge = badge;
                                }
                                append_history_log(&log_path, "Auto-unloaded model (VRAM freed)");
                                ctx.request_repaint();
                            }
                        }
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }

    if recorder.is_recording() {
        let _ = recorder.stop();
        win32_io::set_recording_state(false);
    }
    if let Some(mut h) = hud {
        h.stop();
    }
    if let Some(mut eng) = engine {
        eng.unload_model();
    }
}

pub fn run_gui(root: PathBuf) -> Result<(), String> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([980.0, 740.0])
            .with_min_inner_size([760.0, 580.0])
            .with_title("CodeVoiceInput (Rust + CUDA FlashAttention)"),
        ..Default::default()
    };
    eframe::run_native(
        "CodeVoiceInput",
        options,
        Box::new(move |cc| {
            cc.egui_ctx.set_theme(egui::Theme::Dark);
            setup_fonts(&cc.egui_ctx);
            apply_theme(&cc.egui_ctx);
            Ok(Box::new(VoiceInputGui::new(root, cc.egui_ctx.clone())))
        }),
    )
    .map_err(|e| format!("eframe error: {e}"))
}
