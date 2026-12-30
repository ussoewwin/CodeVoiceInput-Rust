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
use crate::ipc::IpcServer;
use crate::speech_asr::{
    find_catalog_entry, pull_model, resolve_model_file, resolve_speech_runtime, DeviceInfo,
    RuntimeBackend, SpeechAsrEngine, MODEL_CATALOG,
};
use crate::tray::{TrayEvent, TrayIcon};
use crate::vocab::VocabManager;
use crate::win32_io::{self, GlobalHotkeyHook, HotkeyEvent};

// ── Visual palette (layered dark studio theme) ────────────────────────────────
const BG_CANVAS: egui::Color32 = egui::Color32::from_rgb(13, 17, 23);      // #0D1117
const BG_SIDEBAR: egui::Color32 = egui::Color32::from_rgb(18, 23, 33);     // #121721
const BG_CARD: egui::Color32 = egui::Color32::from_rgb(23, 29, 41);        // #171D29
const BG_WELL: egui::Color32 = egui::Color32::from_rgb(11, 14, 20);        // #0B0E14
const BG_NAV_ACTIVE: egui::Color32 = egui::Color32::from_rgb(29, 53, 87);  // #1D3557
const BORDER_SUBTLE: egui::Color32 = egui::Color32::from_rgb(38, 48, 68);  // #263044
const BORDER_WELL: egui::Color32 = egui::Color32::from_rgb(34, 43, 61);    // #222B3D

const ACCENT_BLUE: egui::Color32 = egui::Color32::from_rgb(59, 130, 246);    // #3B82F6
const ACCENT_BLUE_LT: egui::Color32 = egui::Color32::from_rgb(96, 165, 250); // #60A5FA
const ACCENT_CYAN: egui::Color32 = egui::Color32::from_rgb(56, 189, 248);    // #38BDF8
const ACCENT_GREEN: egui::Color32 = egui::Color32::from_rgb(34, 197, 94);    // #22C55E
const ACCENT_RED: egui::Color32 = egui::Color32::from_rgb(239, 68, 68);      // #EF4444
const ACCENT_CORAL: egui::Color32 = egui::Color32::from_rgb(244, 63, 94);    // #F43F5E
const ACCENT_AMBER: egui::Color32 = egui::Color32::from_rgb(245, 158, 11);   // #F59E0B
const ACCENT_PURPLE: egui::Color32 = egui::Color32::from_rgb(167, 139, 250); // #A78BFA

const TEXT_PRIMARY: egui::Color32 = egui::Color32::from_rgb(241, 245, 249);   // #F1F5F9
const TEXT_SECONDARY: egui::Color32 = egui::Color32::from_rgb(148, 163, 184); // #94A3B8
const TEXT_MUTED: egui::Color32 = egui::Color32::from_rgb(100, 116, 139);     // #64748B

const LOGO_BYTES: &[u8] = include_bytes!("../assets/logo-ui.jpg");

fn load_logo_texture(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let img = image::load_from_memory(LOGO_BYTES).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    let color_img = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], img.as_raw());
    Some(ctx.load_texture("app_logo", color_img, egui::TextureOptions::LINEAR))
}

fn load_window_icon() -> Option<egui::IconData> {
    let img = image::load_from_memory(LOGO_BYTES)
        .ok()?
        .resize_exact(64, 64, image::imageops::FilterType::Lanczos3)
        .to_rgba8();
    let (width, height) = img.dimensions();
    Some(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    })
}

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
    pub vad_regions: Option<usize>,
    pub raw_text: String,
    pub final_text: String,
    pub pasted: bool,
}

type IpcReply = Sender<Result<serde_json::Value, String>>;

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
    IpcStartRecord(IpcReply),
    IpcStopRecord {
        wait: bool,
        reply: IpcReply,
    },
    IpcCancelRecord(IpcReply),
    IpcLoadModel {
        model_id: String,
        reply: IpcReply,
    },
    IpcUnloadModel(IpcReply),
    IpcUpdateConfig {
        patch: serde_json::Value,
        reply: IpcReply,
    },
    IpcReloadVocab(IpcReply),
    IpcRescanDirs(IpcReply),
    IpcPasteText {
        text: String,
        restore_clipboard: Option<bool>,
        reply: IpcReply,
    },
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
    hotkey: String,
    left_handed: bool,
    input_mode: String,
    vad_enabled: bool,
    auto_paste: bool,
    show_hud: bool,
    minimize_to_tray: bool,
    auto_stop_silence_ms: u64,
    selected_model_id: String,
    cfg_sync_version: u64,
    vocab_sync_version: u64,
}

fn append_history_log(path: &PathBuf, line: &str) {
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "[{}] {}", win32_io::local_timestamp(), line);
    }
}

fn bold_font(size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name("bold".into()))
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
    fonts.families.insert(
        egui::FontFamily::Name("bold".into()),
        vec!["zen_maru_bold".to_string(), "zen_maru_medium".to_string()],
    );
    fonts
        .families
        .entry(egui::FontFamily::Monospace)
        .or_default()
        .push("zen_maru_medium".to_string());
    ctx.set_fonts(fonts);
}

fn apply_theme(ctx: &egui::Context) {
    let mut style = (*ctx.global_style()).clone();
    style.spacing.item_spacing = egui::vec2(10.0, 8.0);
    style.spacing.button_padding = egui::vec2(12.0, 6.0);
    style.spacing.window_margin = egui::Margin::same(14);
    style.spacing.indent = 14.0;

    style.text_styles.insert(
        egui::TextStyle::Heading,
        bold_font(20.0),
    );
    style.text_styles.insert(
        egui::TextStyle::Body,
        egui::FontId::new(14.5, egui::FontFamily::Proportional),
    );
    style.text_styles.insert(
        egui::TextStyle::Button,
        egui::FontId::new(14.0, egui::FontFamily::Proportional),
    );
    style.text_styles.insert(
        egui::TextStyle::Small,
        egui::FontId::new(12.5, egui::FontFamily::Proportional),
    );
    style.text_styles.insert(
        egui::TextStyle::Monospace,
        egui::FontId::new(13.5, egui::FontFamily::Monospace),
    );

    let mut v = egui::Visuals::dark();
    v.window_fill = BG_CANVAS;
    v.panel_fill = BG_CANVAS;
    v.extreme_bg_color = BG_WELL;
    v.faint_bg_color = egui::Color32::from_rgb(20, 26, 36);
    v.override_text_color = Some(TEXT_PRIMARY);
    v.selection.bg_fill = ACCENT_BLUE;
    v.selection.stroke = egui::Stroke::new(1.0, TEXT_PRIMARY);

    v.widgets.noninteractive.bg_fill = BG_CARD;
    v.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, BORDER_SUBTLE);
    v.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0, TEXT_PRIMARY);
    v.widgets.noninteractive.corner_radius = egui::CornerRadius::same(8);

    v.widgets.inactive.bg_fill = egui::Color32::from_rgb(33, 41, 56);
    v.widgets.inactive.weak_bg_fill = egui::Color32::from_rgb(30, 38, 52);
    v.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, egui::Color32::from_rgb(48, 60, 82));
    v.widgets.inactive.fg_stroke = egui::Stroke::new(1.0, TEXT_PRIMARY);
    v.widgets.inactive.corner_radius = egui::CornerRadius::same(7);

    v.widgets.hovered.bg_fill = egui::Color32::from_rgb(46, 57, 78);
    v.widgets.hovered.weak_bg_fill = egui::Color32::from_rgb(42, 52, 72);
    v.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, ACCENT_BLUE_LT);
    v.widgets.hovered.fg_stroke = egui::Stroke::new(1.0, egui::Color32::WHITE);
    v.widgets.hovered.corner_radius = egui::CornerRadius::same(7);

    v.widgets.active.bg_fill = ACCENT_BLUE;
    v.widgets.active.weak_bg_fill = ACCENT_BLUE;
    v.widgets.active.bg_stroke = egui::Stroke::new(1.0, ACCENT_BLUE_LT);
    v.widgets.active.fg_stroke = egui::Stroke::new(1.0, egui::Color32::WHITE);
    v.widgets.active.corner_radius = egui::CornerRadius::same(7);

    v.widgets.open.bg_fill = egui::Color32::from_rgb(38, 49, 68);
    v.widgets.open.bg_stroke = egui::Stroke::new(1.0, ACCENT_BLUE);

    style.visuals = v;
    ctx.set_global_style(style);
}

fn status_display(status: &str) -> (&'static str, egui::Color32) {
    match status {
        "ready" => ("待機中", ACCENT_GREEN),
        "recording" => ("録音中", ACCENT_RED),
        "transcribing" => ("変換中", ACCENT_AMBER),
        "loading" => ("モデル読込中", ACCENT_BLUE_LT),
        "downloading" => ("ダウンロード中", ACCENT_PURPLE),
        _ => ("未ロード", TEXT_SECONDARY),
    }
}

fn card_frame<R>(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::NONE
        .fill(BG_CARD)
        .stroke(egui::Stroke::new(1.0, BORDER_SUBTLE))
        .corner_radius(10.0)
        .inner_margin(egui::Margin::symmetric(16, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add_contents(ui)
        })
        .inner
}

fn badge_pill(ui: &mut egui::Ui, text: &str, color: egui::Color32) {
    egui::Frame::NONE
        .fill(color.gamma_multiply(0.16))
        .stroke(egui::Stroke::new(1.0, color.gamma_multiply(0.65)))
        .corner_radius(999.0)
        .inner_margin(egui::Margin::symmetric(9, 2))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).color(color).font(bold_font(11.5)));
        });
}

fn seg_pill_button(ui: &mut egui::Ui, label: &str, selected: bool) -> bool {
    let (fill, stroke, text_col) = if selected {
        (ACCENT_BLUE.gamma_multiply(0.28), ACCENT_BLUE_LT, egui::Color32::WHITE)
    } else {
        (egui::Color32::from_rgb(28, 35, 48), BORDER_SUBTLE, TEXT_SECONDARY)
    };
    let btn = egui::Button::new(egui::RichText::new(label).color(text_col).font(if selected {
        bold_font(13.0)
    } else {
        egui::FontId::new(13.0, egui::FontFamily::Proportional)
    }))
    .fill(fill)
    .stroke(egui::Stroke::new(1.0, stroke))
    .corner_radius(7.0)
    .min_size(egui::vec2(0.0, 29.0));
    ui.add(btn).clicked()
}

fn primary_button(ui: &mut egui::Ui, label: &str, color: egui::Color32, min_size: egui::Vec2) -> bool {
    let btn = egui::Button::new(
        egui::RichText::new(label)
            .color(egui::Color32::WHITE)
            .font(bold_font(13.5)),
    )
    .fill(color)
    .stroke(egui::Stroke::new(1.0, color.gamma_multiply(1.25)))
    .corner_radius(8.0)
    .min_size(min_size);
    ui.add(btn).clicked()
}

fn compact_model_name(model_id: Option<&str>) -> String {
    match model_id {
        Some(id) => find_catalog_entry(id)
            .map(|e| e.label.to_string())
            .unwrap_or_else(|| id.to_string()),
        None => "なし".to_string(),
    }
}

fn compact_backend_label(active_device: Option<&str>, badge: &str) -> String {
    if let Some(d) = active_device {
        if d.eq_ignore_ascii_case("cpu") {
            return "CPU · VRAM 0".to_string();
        }
    }
    if badge.contains("CUDA") {
        "CUDA0 · FlashAttention".to_string()
    } else if badge.contains("Vulkan") {
        "Vulkan · フォールバック".to_string()
    } else {
        "CPU".to_string()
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
    tray_icon: Option<TrayIcon>,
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
    logo_tex: Option<egui::TextureHandle>,
    is_elevated: bool,
    seen_cfg_sync: u64,
    seen_vocab_sync: u64,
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
            hotkey: cfg.hotkey.clone(),
            left_handed: cfg.left_handed,
            input_mode: cfg.input_mode.clone(),
            vad_enabled: cfg.vad_enabled,
            auto_paste: cfg.auto_paste,
            show_hud: cfg.show_hud,
            minimize_to_tray: cfg.minimize_to_tray,
            auto_stop_silence_ms: cfg.auto_stop_silence_ms,
            selected_model_id: cfg.selected_model_id.clone(),
            cfg_sync_version: 0,
            vocab_sync_version: 0,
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

        let (tray_tx, tray_rx) = mpsc::channel::<TrayEvent>();
        let ctx_tray = ctx.clone();
        let tray_icon = TrayIcon::start(
            cfg.minimize_to_tray,
            tray_tx,
            Some(Arc::new(move || ctx_tray.request_repaint())),
        )
        .ok();
        {
            let cmd_tx_tr = cmd_tx.clone();
            let stop_tr = Arc::clone(&shutting_down);
            let ctx_tr = ctx.clone();
            thread::Builder::new()
                .name("TrayForwarder".into())
                .spawn(move || {
                    while !stop_tr.load(Ordering::Relaxed) {
                        match tray_rx.recv_timeout(Duration::from_millis(200)) {
                            Ok(TrayEvent::Show) => {
                                ctx_tr.request_repaint();
                            }
                            Ok(TrayEvent::ToggleRecord) => {
                                let _ = cmd_tx_tr.send(WorkerCmd::ToggleRecord);
                            }
                            Ok(TrayEvent::UnloadModel) => {
                                let _ = cmd_tx_tr.send(WorkerCmd::UnloadModel);
                            }
                            Ok(TrayEvent::Exit) => {
                                if let Some(h) = win32_io::find_self_main_hwnd() {
                                    win32_io::post_close_window(h);
                                } else {
                                    ctx_tr.send_viewport_cmd(egui::ViewportCommand::Close);
                                    ctx_tr.request_repaint();
                                }
                                break;
                            }
                            Err(mpsc::RecvTimeoutError::Timeout) => continue,
                            Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        }
                    }
                })
                .ok();
        }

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
            let cmd_tx_ipc = cmd_tx.clone();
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
                        cmd_tx_ipc,
                        ctx_w,
                        stop_w,
                    );
                })
                .ok();
        }

        let logo_tex = load_logo_texture(&ctx);
        let is_elevated = win32_io::is_process_elevated();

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
            tray_icon,
            live_rms,
            waveform,
            mic_devices,
            tab: Tab::Main,
            new_rep_from: String::new(),
            new_rep_to: String::new(),
            new_term: String::new(),
            preview_input: "ルストで最後のラストを修正して、求援イメージとLoRA Loaderと縫着をテスト".to_string(),
            preview_vocab,
            history_filter: String::new(),
            toast_msg: String::new(),
            toast_until: None,
            shutting_down,
            logo_tex,
            is_elevated,
            seen_cfg_sync: 0,
            seen_vocab_sync: 0,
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
        if let Some(tray) = &self.tray_icon {
            tray.set_minimize_to_tray(self.cfg.minimize_to_tray);
        }
        let _ = self.cmd_tx.send(WorkerCmd::UpdateConfig(self.cfg.clone()));
    }

    fn apply_vocab_change(&mut self) {
        self.preview_vocab.update_data(self.vocab_editor.clone());
        let _ = self.cmd_tx.send(WorkerCmd::UpdateVocab(self.vocab_editor.clone()));
        self.show_toast("辞書を保存して反映しました");
    }

    fn active_toast(&self) -> Option<&str> {
        self.toast_until.and_then(|u| {
            if Instant::now() < u && !self.toast_msg.is_empty() {
                Some(self.toast_msg.as_str())
            } else {
                None
            }
        })
    }

    fn render_sidebar(&mut self, ui: &mut egui::Ui, snap: &SharedUiState) {
        ui.add_space(4.0);
        // Brand block
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(10.0, 34.0), egui::Sense::hover());
            ui.painter().rect_filled(rect, 4.0, ACCENT_BLUE);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.label(egui::RichText::new("CodeVoiceInput").font(bold_font(17.5)).color(TEXT_PRIMARY));
                ui.label(egui::RichText::new("Rust · FlashAttention").size(11.5).color(TEXT_MUTED));
            });
        });

        ui.add_space(12.0);

        // Navigation buttons
        for (target, icon, label) in [
            (Tab::Main, "●", "メイン"),
            (Tab::ModelGpu, "◆", "モデル・GPU"),
            (Tab::Vocab, "≡", "辞書・誤変換"),
            (Tab::History, "■", "履歴・ログ"),
        ] {
            let active = self.tab == target;
            let fill = if active { BG_NAV_ACTIVE } else { egui::Color32::TRANSPARENT };
            let stroke = if active {
                egui::Stroke::new(1.0, ACCENT_BLUE.gamma_multiply(0.55))
            } else {
                egui::Stroke::NONE
            };
            let text_col = if active { ACCENT_BLUE_LT } else { TEXT_SECONDARY };
            let btn = egui::Button::new(
                egui::RichText::new(format!("{icon}   {label}"))
                    .color(text_col)
                    .font(if active {
                        bold_font(14.0)
                    } else {
                        egui::FontId::new(14.0, egui::FontFamily::Proportional)
                    }),
            )
            .fill(fill)
            .stroke(stroke)
            .corner_radius(8.0)
            .min_size(egui::vec2(ui.available_width(), 38.0));

            let resp = ui.add(btn);
            if resp.clicked() {
                self.tab = target;
            }
            ui.add_space(2.0);
        }

        ui.add_space(10.0);

        // System status card directly below navigation buttons
        egui::Frame::NONE
            .fill(BG_CARD)
            .stroke(egui::Stroke::new(1.0, BORDER_SUBTLE))
            .corner_radius(10.0)
            .inner_margin(egui::Margin::same(12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let (st_label, st_color) = status_display(&snap.status);

                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("システム状態").font(bold_font(12.0)).color(TEXT_MUTED));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        badge_pill(ui, &format!("● {st_label}"), st_color);
                    });
                });

                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new(compact_model_name(snap.active_model_id.as_deref()))
                        .font(bold_font(12.5))
                        .color(TEXT_PRIMARY),
                );
                ui.add_space(2.0);
                let bk_text = compact_backend_label(snap.active_device.as_deref(), &snap.backend_badge);
                let bk_col = if bk_text.contains("CUDA") { ACCENT_CYAN } else { ACCENT_GREEN };
                ui.label(egui::RichText::new(bk_text).size(11.5).color(bk_col));

                let vad_label = if snap.vad_available && self.cfg.vad_enabled {
                    "Silero VAD v6.2: ON"
                } else if snap.vad_available {
                    "Silero VAD v6.2: OFF"
                } else {
                    "Silero VAD: 未配置"
                };
                let vad_col = if snap.vad_available && self.cfg.vad_enabled {
                    ACCENT_GREEN
                } else {
                    TEXT_MUTED
                };
                ui.label(egui::RichText::new(vad_label).size(11.5).color(vad_col));

                let (elev_label, elev_col) = if self.is_elevated {
                    ("管理者権限: ON", ACCENT_GREEN)
                } else {
                    ("管理者権限: OFF (通常権限)", ACCENT_AMBER)
                };
                ui.label(egui::RichText::new(elev_label).size(11.5).color(elev_col));

                ui.add_space(10.0);
                let w = ui.available_width();
                if snap.active_model_id.is_some() {
                    let btn = egui::Button::new(
                        egui::RichText::new("VRAM 解放").color(TEXT_PRIMARY).font(bold_font(12.5)),
                    )
                    .fill(egui::Color32::from_rgb(38, 46, 62))
                    .stroke(egui::Stroke::new(1.0, BORDER_SUBTLE))
                    .corner_radius(7.0)
                    .min_size(egui::vec2(w, 32.0));
                    if ui.add(btn).clicked() {
                        let _ = self.cmd_tx.send(WorkerCmd::UnloadModel);
                    }
                } else if snap.status != "loading" && snap.status != "downloading" {
                    if primary_button(ui, "モデル読込", ACCENT_BLUE, egui::vec2(w, 32.0)) {
                        let _ = self.cmd_tx.send(WorkerCmd::LoadModel(self.cfg.selected_model_id.clone()));
                    }
                } else {
                    ui.centered_and_justified(|ui| {
                        ui.small(egui::RichText::new("処理中...").color(TEXT_MUTED));
                    });
                }
            });

        // Bottom-pinned tuxedo rabbit logo
        if let Some(tex) = &self.logo_tex {
            ui.with_layout(egui::Layout::bottom_up(egui::Align::Center), |ui| {
                ui.add_space(2.0);
                let side = ui
                    .available_width()
                    .min((ui.available_height() - 8.0).max(80.0))
                    .min(192.0);
                egui::Frame::NONE
                    .stroke(egui::Stroke::new(1.0, BORDER_SUBTLE))
                    .corner_radius(egui::CornerRadius::same(10))
                    .show(ui, |ui| {
                        ui.add(
                            egui::Image::new((tex.id(), egui::vec2(side, side)))
                                .corner_radius(egui::CornerRadius::same(10)),
                        );
                    });
            });
        }
    }

    fn render_main_tab(&mut self, ui: &mut egui::Ui, snap: &SharedUiState) {
        if !snap.last_error.is_empty() {
            egui::Frame::NONE
                .fill(ACCENT_RED.gamma_multiply(0.14))
                .stroke(egui::Stroke::new(1.0, ACCENT_RED.gamma_multiply(0.7)))
                .corner_radius(8.0)
                .inner_margin(egui::Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.colored_label(egui::Color32::from_rgb(255, 180, 180), &snap.last_error);
                });
            ui.add_space(10.0);
        }

        // ── Card 1: Hero Control & Live Waveform Visualizer ──
        card_frame(ui, |ui| {
            let hk_name = win32_io::hotkey_label(&self.cfg.hotkey);
            let gesture = if self.cfg.input_mode.eq_ignore_ascii_case("push_to_talk") {
                format!("[{hk_name}] 長押し中のみ録音 → 離すと自動入力")
            } else if self.cfg.hotkey.eq_ignore_ascii_case("lctrl")
                || self.cfg.hotkey.eq_ignore_ascii_case("rctrl")
            {
                format!("[{hk_name}] 少し長押しで開始 → もう一回押すと自動入力")
            } else {
                format!("[{hk_name}] 押して開始 → 再押しで自動入力")
            };

            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("音声入力モニター").font(bold_font(16.5)).color(TEXT_PRIMARY));
                        ui.add_space(4.0);
                        badge_pill(ui, &gesture, ACCENT_BLUE_LT);
                    });
                    if snap.target_window_title.is_empty() {
                        ui.label(
                            egui::RichText::new("● 入力先: チャット欄やエディタをクリックすると自動検出します")
                                .size(12.5)
                                .color(TEXT_MUTED),
                        );
                    } else {
                        ui.label(
                            egui::RichText::new(format!("● 入力先: {}", snap.target_window_title))
                                .size(12.5)
                                .color(ACCENT_GREEN),
                        );
                    }
                });

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let is_rec = snap.status == "recording";
                    let (btn_txt, btn_col) = if is_rec {
                        ("■ 録音停止・入力", ACCENT_RED)
                    } else {
                        ("● 録音開始", ACCENT_BLUE)
                    };
                    if primary_button(ui, btn_txt, btn_col, egui::vec2(148.0, 38.0)) {
                        let _ = self.cmd_tx.send(WorkerCmd::ToggleRecord);
                    }
                });
            });

            ui.add_space(10.0);

            // Recessed waveform visualizer
            let rms = f32::from_bits(self.live_rms.load(Ordering::Relaxed));
            let desired = egui::vec2(ui.available_width(), 78.0);
            let (rect, _) = ui.allocate_exact_size(desired, egui::Sense::hover());
            let painter = ui.painter();
            painter.rect_filled(rect, 8.0, BG_WELL);
            painter.rect_stroke(
                rect,
                8.0,
                egui::Stroke::new(
                    1.0,
                    if snap.status == "recording" {
                        ACCENT_CORAL.gamma_multiply(0.65)
                    } else {
                        BORDER_WELL
                    },
                ),
                egui::StrokeKind::Inside,
            );

            let cy = rect.center().y;
            painter.line_segment(
                [egui::pos2(rect.left() + 12.0, cy), egui::pos2(rect.right() - 12.0, cy)],
                egui::Stroke::new(1.0, egui::Color32::from_rgb(30, 38, 54)),
            );

            let bars: Vec<f32> = self
                .waveform
                .lock()
                .map(|w| w.iter().copied().collect())
                .unwrap_or_default();
            if !bars.is_empty() {
                let pad_x = 14.0;
                let inner_w = (rect.width() - pad_x * 2.0).max(1.0);
                let n = bars.len() as f32;
                let step = inner_w / n;
                let bar_w = (step - 3.0).max(2.5);
                let is_rec = snap.status == "recording";
                for (i, v) in bars.iter().enumerate() {
                    let norm = v.clamp(0.03, 1.0);
                    let h = ((rect.height() - 22.0) * norm).max(3.0);
                    let x = rect.left() + pad_x + i as f32 * step + 1.5;
                    let col = if !is_rec {
                        ACCENT_CYAN.gamma_multiply(0.45 + norm * 0.45)
                    } else if norm > 0.72 {
                        ACCENT_AMBER
                    } else {
                        ACCENT_CORAL
                    };
                    let bar_rect = egui::Rect::from_min_max(
                        egui::pos2(x, cy - h * 0.5),
                        egui::pos2(x + bar_w, cy + h * 0.5),
                    );
                    painter.rect_filled(bar_rect, 2.5, col);
                }
            }

            // Monospace RMS readout overlay (top-right inside well)
            painter.text(
                egui::pos2(rect.right() - 12.0, rect.top() + 10.0),
                egui::Align2::RIGHT_TOP,
                format!("RMS {:.4}", rms),
                egui::FontId::new(11.5, egui::FontFamily::Monospace),
                TEXT_MUTED,
            );
        });

        ui.add_space(10.0);

        // ── Row 2: Balanced 2-Column Settings Cards ──
        let mut changed = false;
        ui.columns(2, |cols| {
            // Left card: Hotkey & Input mode
            card_frame(&mut cols[0], |ui| {
                ui.set_min_height(168.0);
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("ショートカット & 入力方式").font(bold_font(14.5)).color(TEXT_PRIMARY));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let resp = ui
                            .checkbox(&mut self.cfg.left_handed, "左利き")
                            .on_hover_text("有効にすると録音開始・終了のコントロールキーを Left Ctrl から Right Ctrl へ切り替えます");
                        if resp.changed() {
                            self.cfg.hotkey = if self.cfg.left_handed {
                                "rctrl".to_string()
                            } else {
                                "lctrl".to_string()
                            };
                            changed = true;
                        }
                    });
                });
                ui.add_space(6.0);
                ui.label(egui::RichText::new("起動キー").size(12.0).color(TEXT_MUTED));
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                    for (key, lbl) in [
                        ("lctrl", "Left Ctrl"),
                        ("rctrl", "Right Ctrl"),
                        ("ctrl+shift+space", "Ctrl+Shift+Space"),
                        ("alt+space", "Alt+Space"),
                        ("f9", "F9"),
                    ] {
                        let sel = self.cfg.hotkey.eq_ignore_ascii_case(key);
                        if seg_pill_button(ui, lbl, sel) && !sel {
                            self.cfg.hotkey = key.to_string();
                            if key == "rctrl" {
                                self.cfg.left_handed = true;
                            } else if key == "lctrl" {
                                self.cfg.left_handed = false;
                            }
                            changed = true;
                        }
                    }
                });

                ui.add_space(8.0);
                ui.label(egui::RichText::new("入力方式").size(12.0).color(TEXT_MUTED));
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                    let is_toggle = !self.cfg.input_mode.eq_ignore_ascii_case("push_to_talk");
                    if seg_pill_button(ui, "Toggle (ハンズフリー)", is_toggle) && !is_toggle {
                        self.cfg.input_mode = "toggle".to_string();
                        changed = true;
                    }
                    if seg_pill_button(ui, "Push-to-Talk (長押し)", !is_toggle) && is_toggle {
                        self.cfg.input_mode = "push_to_talk".to_string();
                        changed = true;
                    }
                });

                if self.hotkey_hook.is_none() {
                    ui.add_space(4.0);
                    ui.colored_label(ACCENT_AMBER, "警告: グローバルフックの登録に失敗しました");
                }
            });

            // Right card: Behavior options
            card_frame(&mut cols[1], |ui| {
                ui.set_min_height(168.0);
                ui.label(egui::RichText::new("動作オプション").font(bold_font(14.5)).color(TEXT_PRIMARY));
                ui.add_space(6.0);
                ui.columns(2, |c| {
                    changed |= c[0].checkbox(&mut self.cfg.show_hud, "フローティング HUD").changed();
                    changed |= c[0].checkbox(&mut self.cfg.auto_paste, "自動貼り付け (Ctrl+V)").changed();
                    changed |= c[0].checkbox(&mut self.cfg.sound_effects, "効果音").changed();
                    changed |= c[0].checkbox(&mut self.cfg.minimize_to_tray, "最小化時にトレイ収納").changed();
                    changed |= c[1].checkbox(&mut self.cfg.swallow_hotkey, "他アプリへキー横取り").changed();
                    changed |= c[1].checkbox(&mut self.cfg.restore_clipboard, "クリップボード復元").changed();
                    changed |= c[1].checkbox(&mut self.cfg.vad_enabled, "Silero VAD 有効").changed();
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Toggle 無音自動停止:").size(12.5).color(TEXT_SECONDARY));
                    let mut ms = self.cfg.auto_stop_silence_ms as i64;
                    if ui.add(egui::DragValue::new(&mut ms).range(0..=10000).suffix(" ms")).changed() {
                        self.cfg.auto_stop_silence_ms = ms.max(0) as u64;
                        changed = true;
                    }
                    ui.label(egui::RichText::new("(0=手動)").size(11.5).color(TEXT_MUTED));
                });
            });
        });

        if changed {
            self.apply_config_change();
        }

        ui.add_space(10.0);

        // ── Card 3: Latest Recognition Result (fills remaining height cleanly) ──
        let rem_h = ui.available_height().max(170.0);
        egui::Frame::NONE
            .fill(BG_CARD)
            .stroke(egui::Stroke::new(1.0, BORDER_SUBTLE))
            .corner_radius(10.0)
            .inner_margin(egui::Margin::symmetric(16, 12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.set_min_height((rem_h - 2.0).max(150.0));

                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("最新の認識結果").font(bold_font(15.0)).color(TEXT_PRIMARY));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if snap.last_audio_sec > 0.0 || snap.last_infer_ms > 0.0 {
                            if let Some(n) = snap.last_vad_regions {
                                badge_pill(ui, &format!("VAD {n}区間"), ACCENT_GREEN);
                            }
                            if snap.last_used_keywords {
                                badge_pill(ui, "Keywords", ACCENT_GREEN);
                            }
                            if snap.last_used_prompt {
                                badge_pill(ui, "Prompt", ACCENT_BLUE_LT);
                            }
                            badge_pill(ui, &format!("推論 {:.0}ms", snap.last_infer_ms), ACCENT_AMBER);
                            badge_pill(ui, &format!("音声 {:.2}s", snap.last_audio_sec), TEXT_SECONDARY);
                        }
                    });
                });

                ui.add_space(6.0);

                let has_diff = !snap.last_raw.is_empty() && snap.last_raw != snap.last_text;
                let footer_reserve = if has_diff { 84.0 } else { 62.0 };
                let box_h = (ui.available_height() - footer_reserve).max(76.0);

                let mut text = snap.last_text.clone();
                let hk_name = win32_io::hotkey_label(&self.cfg.hotkey);
                let result_hint = if self.cfg.input_mode.eq_ignore_ascii_case("push_to_talk") {
                    format!("チャット欄をクリック → [{hk_name}] を長押しして話す → 離すと自動入力されます。")
                } else if self.cfg.hotkey.eq_ignore_ascii_case("lctrl")
                    || self.cfg.hotkey.eq_ignore_ascii_case("rctrl")
                {
                    format!("チャット欄をクリック → [{hk_name}] を少し長押しで開始 → もう一回押すと自動入力されます。")
                } else {
                    format!("チャット欄をクリック → [{hk_name}] を押して開始 → 再押しで自動入力されます。")
                };
                egui::Frame::NONE
                    .fill(BG_WELL)
                    .stroke(egui::Stroke::new(1.0, BORDER_WELL))
                    .corner_radius(8.0)
                    .inner_margin(egui::Margin::same(10))
                    .show(ui, |ui| {
                        ui.add_sized(
                            [ui.available_width(), (box_h - 20.0).max(56.0)],
                            egui::TextEdit::multiline(&mut text)
                                .frame(egui::Frame::NONE)
                                .font(egui::FontId::new(15.0, egui::FontFamily::Proportional))
                                .hint_text(result_hint),
                        );
                    });

                if has_diff {
                    ui.add_space(3.0);
                    ui.label(
                        egui::RichText::new(format!("RAW: {}", snap.last_raw))
                            .size(12.0)
                            .color(TEXT_MUTED),
                    );
                }

                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let enabled = !snap.last_text.is_empty();
                    ui.add_enabled_ui(enabled, |ui| {
                        if primary_button(ui, "入力先へ再貼り付け (Ctrl+V)", ACCENT_BLUE, egui::vec2(0.0, 32.0)) {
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
                        if ui.add_sized([76.0, 32.0], egui::Button::new("コピー")).clicked() {
                            if win32_io::set_clipboard_text(&snap.last_text) {
                                self.show_toast("クリップボードへコピーしました");
                            }
                        }
                    });
                    if ui.add_sized([124.0, 32.0], egui::Button::new("フォルダを開く")).clicked() {
                        win32_io::open_path_in_shell(&self.root);
                    }
                    if let Some(msg) = self.active_toast() {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.colored_label(ACCENT_GREEN, format!("✓ {msg}"));
                        });
                    }
                });
            });
    }

    fn render_model_gpu_tab(&mut self, ui: &mut egui::Ui, snap: &SharedUiState) {
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            // Hardware card
            card_frame(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(format!("推論環境 (speech.cpp {})", snap.library_version))
                            .font(bold_font(16.0))
                            .color(TEXT_PRIMARY),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let vad_col = if snap.vad_available { ACCENT_GREEN } else { TEXT_MUTED };
                        badge_pill(
                            ui,
                            if snap.vad_available { "Silero VAD v6.2 (CPU)" } else { "Silero VAD 未配置" },
                            vad_col,
                        );
                        badge_pill(ui, &snap.backend_badge, ACCENT_CYAN);
                    });
                });
                ui.add_space(8.0);
                for d in &snap.devices {
                    let total_gb = d.total_bytes as f64 / 1e9;
                    let free_gb = d.free_bytes as f64 / 1e9;
                    let used_ratio = if total_gb > 0.0 {
                        ((total_gb - free_gb) / total_gb).clamp(0.0, 1.0) as f32
                    } else {
                        0.0
                    };
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(&d.name).font(bold_font(13.5)).color(TEXT_PRIMARY));
                        badge_pill(ui, &d.kind.to_ascii_uppercase(), if d.kind == "gpu" { ACCENT_BLUE_LT } else { TEXT_SECONDARY });
                        ui.label(egui::RichText::new(&d.description).size(13.0).color(TEXT_SECONDARY));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.monospace(format!("空き {:.1} / {:.1} GB", free_gb, total_gb));
                        });
                    });
                    if total_gb > 0.0 {
                        let pb = egui::ProgressBar::new(used_ratio)
                            .desired_height(6.0)
                            .fill(if d.kind == "gpu" { ACCENT_BLUE } else { ACCENT_GREEN });
                        ui.add(pb);
                    }
                    ui.add_space(4.0);
                }
            });

            if !snap.download_status.is_empty() {
                ui.add_space(8.0);
                card_frame(ui, |ui| {
                    ui.colored_label(ACCENT_PURPLE, format!("ダウンロード進行中: {}", snap.download_status));
                });
            }

            ui.add_space(12.0);
            ui.label(egui::RichText::new("ASR モデル一覧").font(bold_font(15.5)).color(TEXT_PRIMARY));
            ui.add_space(4.0);

            let models_dir = self.root.join("models");
            for entry in MODEL_CATALOG {
                let local_file = resolve_model_file(&models_dir, entry, &snap.model_paths);
                let is_active = snap.active_model_id.as_deref() == Some(entry.id);
                let is_downloading = snap.downloading_model.as_deref() == Some(entry.id);

                let border = if is_active { ACCENT_GREEN.gamma_multiply(0.8) } else { BORDER_SUBTLE };
                egui::Frame::NONE
                    .fill(BG_CARD)
                    .stroke(egui::Stroke::new(if is_active { 1.5 } else { 1.0 }, border))
                    .corner_radius(10.0)
                    .inner_margin(egui::Margin::symmetric(16, 11))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(entry.label).font(bold_font(14.5)).color(TEXT_PRIMARY));
                            badge_pill(ui, entry.size_label, TEXT_SECONDARY);
                            if entry.prefer_cpu {
                                badge_pill(ui, "CPU · VRAM 0", ACCENT_GREEN);
                            } else if entry.supports_prompt {
                                badge_pill(ui, "FlashAttention", ACCENT_CYAN);
                            }
                            if entry.supports_prompt {
                                badge_pill(ui, "Prompt", ACCENT_BLUE_LT);
                            }
                            if entry.supports_keywords {
                                badge_pill(ui, "Keywords 直接ブースト", ACCENT_GREEN);
                            }
                            if is_active {
                                badge_pill(ui, "● 使用中", ACCENT_GREEN);
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if local_file.is_some() {
                                    if !is_active {
                                        if primary_button(ui, "選択してロード", ACCENT_BLUE, egui::vec2(124.0, 30.0)) {
                                            self.cfg.selected_model_id = entry.id.to_string();
                                            self.apply_config_change();
                                            let _ = self.cmd_tx.send(WorkerCmd::LoadModel(entry.id.to_string()));
                                        }
                                    }
                                } else if is_downloading {
                                    badge_pill(ui, "DL中...", ACCENT_PURPLE);
                                } else if ui
                                    .add_sized([116.0, 30.0], egui::Button::new("ダウンロード"))
                                    .clicked()
                                {
                                    let _ = self.cmd_tx.send(WorkerCmd::PullModel(entry.id.to_string()));
                                }
                            });
                        });
                        ui.add_space(2.0);
                        ui.label(
                            egui::RichText::new(format!("{}   |   言語: {}", entry.description, entry.languages))
                                .size(12.5)
                                .color(TEXT_SECONDARY),
                        );
                    });
                ui.add_space(6.0);
            }

            ui.add_space(8.0);
            // 2-column detailed settings
            let mut changed = false;
            ui.columns(2, |cols| {
                card_frame(&mut cols[0], |ui| {
                    ui.label(egui::RichText::new("マイク & VAD 設定").font(bold_font(14.5)).color(TEXT_PRIMARY));
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label("マイク:");
                        let current_mic = self.cfg.mic_device.clone().unwrap_or_default();
                        let selected_label = if current_mic.is_empty() {
                            "既定のマイク".to_string()
                        } else {
                            current_mic.clone()
                        };
                        egui::ComboBox::from_id_salt("mic_select")
                            .width(210.0)
                            .selected_text(selected_label)
                            .show_ui(ui, |ui| {
                                if ui.selectable_label(self.cfg.mic_device.is_none(), "既定のマイク").clicked() {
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
                        if ui.button("↻").clicked() {
                            self.mic_devices = audio_in::list_input_devices();
                        }
                    });
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label("言語:");
                        for (code, lbl) in [("ja", "日本語"), ("auto", "自動"), ("en", "英語")] {
                            let sel = self.cfg.language == code;
                            if seg_pill_button(ui, lbl, sel) && !sel {
                                self.cfg.language = code.to_string();
                                changed = true;
                            }
                        }
                    });
                    ui.add_space(6.0);
                    changed |= ui.checkbox(&mut self.cfg.vad_enabled, "Silero VAD を使用 (無音・打鍵音カット)").changed();
                    ui.horizontal(|ui| {
                        ui.label("VAD しきい値:");
                        changed |= ui.add(egui::Slider::new(&mut self.cfg.vad_threshold, 0.10..=0.90)).changed();
                    });
                    ui.horizontal(|ui| {
                        ui.label("最短録音秒数:");
                        changed |= ui.add(egui::Slider::new(&mut self.cfg.min_duration_sec, 0.1..=1.5).suffix(" s")).changed();
                    });
                });

                card_frame(&mut cols[1], |ui| {
                    ui.label(egui::RichText::new("Keywords & VRAM 管理").font(bold_font(14.5)).color(TEXT_PRIMARY));
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label("Keywords 強度:");
                        changed |= ui.add(egui::Slider::new(&mut self.cfg.keywords_alpha, 0.0..=4.0)).changed();
                    });
                    changed |= ui
                        .checkbox(&mut self.cfg.keywords_guard, "Keywords 誤爆防止ガード (keywords_guard)")
                        .changed();
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label("無音 RMS しきい値:");
                        changed |= ui.add(egui::Slider::new(&mut self.cfg.silence_rms_threshold, 0.0..=0.01)).changed();
                    });
                    ui.horizontal(|ui| {
                        ui.label("クリップボード復元遅延:");
                        let mut ms = self.cfg.restore_clipboard_delay_ms as i64;
                        if ui.add(egui::DragValue::new(&mut ms).range(100..=2000).suffix(" ms")).changed() {
                            self.cfg.restore_clipboard_delay_ms = ms.max(100) as u64;
                            changed = true;
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("自動 VRAM 解放 (0=無効):");
                        let mut secs = self.cfg.auto_unload_seconds as i64;
                        if ui.add(egui::DragValue::new(&mut secs).range(0..=7200).suffix(" 秒")).changed() {
                            self.cfg.auto_unload_seconds = secs.max(0) as u64;
                            changed = true;
                        }
                    });
                    changed |= ui.checkbox(&mut self.cfg.preload_model, "起動時にモデルを自動ロード").changed();
                });
            });
            if changed {
                self.apply_config_change();
            }
        });
    }

    fn render_vocab_tab(&mut self, ui: &mut egui::Ui, snap: &SharedUiState) {
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            // Live test preview
            card_frame(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("誤変換テストプレビュー").font(bold_font(15.0)).color(TEXT_PRIMARY));
                    if let Some(msg) = self.active_toast() {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.colored_label(ACCENT_GREEN, format!("✓ {msg}"));
                        });
                    }
                });
                ui.add_space(6.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.preview_input)
                        .desired_width(f32::INFINITY)
                        .margin(egui::Margin::symmetric(10, 7)),
                );
                ui.add_space(6.0);
                let out = self.preview_vocab.postprocess(&self.preview_input);
                egui::Frame::NONE
                    .fill(ACCENT_GREEN.gamma_multiply(0.10))
                    .stroke(egui::Stroke::new(1.0, ACCENT_GREEN.gamma_multiply(0.45)))
                    .corner_radius(7.0)
                    .inner_margin(egui::Margin::symmetric(12, 7))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(egui::RichText::new(format!("→  {out}")).color(ACCENT_GREEN).font(bold_font(14.0)));
                    });
            });

            ui.add_space(10.0);

            // Replacement rules card
            card_frame(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(format!("誤変換の置換ルール ({} 件)", self.vocab_editor.replacements.len()))
                            .font(bold_font(15.0))
                            .color(TEXT_PRIMARY),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("vocab.json を開く").clicked() {
                            win32_io::open_path_in_shell(&self.vocab_path);
                        }
                    });
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.new_rep_from)
                            .hint_text("誤変換 (例: 縫着)")
                            .desired_width(210.0),
                    );
                    ui.label(egui::RichText::new("→").color(TEXT_MUTED));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.new_rep_to)
                            .hint_text("正しい表記 (例: Nunchaku)")
                            .desired_width(210.0),
                    );
                    if primary_button(ui, "追加 & 保存", ACCENT_BLUE, egui::vec2(108.0, 29.0)) {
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
                ui.add_space(8.0);
                let mut remove_key: Option<String> = None;
                egui::Grid::new("rep_grid")
                    .num_columns(4)
                    .spacing([18.0, 6.0])
                    .min_col_width(40.0)
                    .striped(true)
                    .show(ui, |ui| {
                        for (k, v) in &self.vocab_editor.replacements {
                            ui.label(k);
                            ui.label(egui::RichText::new("→").color(TEXT_MUTED));
                            ui.label(egui::RichText::new(v).monospace().color(ACCENT_CYAN));
                            if ui.small_button("× 削除").clicked() {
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

            ui.add_space(10.0);

            // Prompt terms & auto scan
            card_frame(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(format!(
                            "技術用語ヒント (prompt: {} 件 / 自動スキャン: {} 件)",
                            self.vocab_editor.initial_prompt_terms.len(),
                            snap.scanned_repos_count
                        ))
                        .font(bold_font(15.0))
                        .color(TEXT_PRIMARY),
                    );
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let changed = ui
                        .checkbox(&mut self.cfg.auto_scan_enabled, "リポジトリフォルダを自動スキャン (config.json)")
                        .changed();
                    if ui.button("↻ 再スキャン").clicked() {
                        let _ = self.cmd_tx.send(WorkerCmd::RescanDirs);
                        self.show_toast("リポジトリを再スキャンしました");
                    }
                    if changed {
                        self.apply_config_change();
                        let _ = self.cmd_tx.send(WorkerCmd::RescanDirs);
                    }
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.new_term)
                            .hint_text("用語を追加 (例: MyCustomNode)")
                            .desired_width(260.0),
                    );
                    if primary_button(ui, "追加 & 保存", ACCENT_BLUE, egui::vec2(108.0, 29.0)) {
                        let t = self.new_term.trim().to_string();
                        if !t.is_empty() && !self.vocab_editor.initial_prompt_terms.contains(&t) {
                            self.vocab_editor.initial_prompt_terms.push(t);
                            self.new_term.clear();
                            self.apply_vocab_change();
                        }
                    }
                });
                ui.add_space(8.0);
                let mut remove_idx: Option<usize> = None;
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                    for (i, term) in self.vocab_editor.initial_prompt_terms.iter().enumerate() {
                        egui::Frame::NONE
                            .fill(egui::Color32::from_rgb(30, 38, 52))
                            .stroke(egui::Stroke::new(1.0, BORDER_SUBTLE))
                            .corner_radius(999.0)
                            .inner_margin(egui::Margin::symmetric(10, 3))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 5.0;
                                    ui.label(egui::RichText::new(term).size(12.5).color(TEXT_PRIMARY));
                                    if ui
                                        .add(egui::Button::new(egui::RichText::new("×").size(12.0).color(TEXT_MUTED)).frame(false))
                                        .clicked()
                                    {
                                        remove_idx = Some(i);
                                    }
                                });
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
        card_frame(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("認識履歴").font(bold_font(15.5)).color(TEXT_PRIMARY));
                ui.add_space(6.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.history_filter)
                        .hint_text("キーワードで検索...")
                        .desired_width(240.0),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("表示クリア").clicked() {
                        if let Ok(mut st) = self.shared.lock() {
                            st.history.clear();
                        }
                    }
                    if ui.button("history.log を開く").clicked() {
                        if !self.history_log_path.exists() {
                            let _ = fs::write(&self.history_log_path, "");
                        }
                        win32_io::open_path_in_shell(&self.history_log_path);
                    }
                });
            });
        });

        ui.add_space(10.0);

        let filter = self.history_filter.trim().to_ascii_lowercase();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for entry in snap.history.iter().rev() {
                if !filter.is_empty()
                    && !entry.final_text.to_ascii_lowercase().contains(&filter)
                    && !entry.raw_text.to_ascii_lowercase().contains(&filter)
                {
                    continue;
                }
                card_frame(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(&entry.timestamp).monospace().size(12.0).color(TEXT_MUTED));
                        badge_pill(ui, &entry.model_id, ACCENT_BLUE_LT);
                        badge_pill(ui, &format!("{:.2}s", entry.audio_sec), TEXT_SECONDARY);
                        badge_pill(ui, &format!("{:.0}ms", entry.infer_ms), ACCENT_AMBER);
                        if let Some(n) = entry.vad_regions {
                            badge_pill(ui, &format!("VAD {n}"), ACCENT_GREEN);
                        }
                        if entry.pasted {
                            badge_pill(ui, "自動入力", ACCENT_GREEN);
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("コピー").clicked() {
                                if win32_io::set_clipboard_text(&entry.final_text) {
                                    self.show_toast("コピーしました");
                                }
                            }
                            if ui.small_button("再貼り付け").clicked() {
                                let t = entry.final_text.clone();
                                let hwnd = snap.last_target_hwnd;
                                let restore = self.cfg.restore_clipboard;
                                let pd = self.cfg.paste_delay_ms;
                                let rd = self.cfg.restore_clipboard_delay_ms;
                                thread::spawn(move || {
                                    win32_io::paste_text_to_target(&t, hwnd, restore, pd, rd);
                                });
                                self.show_toast("入力先へ再貼り付けしました");
                            }
                        });
                    });
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new(&entry.final_text).size(14.5).color(TEXT_PRIMARY));
                    if entry.raw_text != entry.final_text {
                        ui.add_space(2.0);
                        ui.label(egui::RichText::new(format!("RAW: {}", entry.raw_text)).size(12.0).color(TEXT_MUTED));
                    }
                });
                ui.add_space(6.0);
            }
            if snap.history.is_empty() {
                card_frame(ui, |ui| {
                    ui.label(egui::RichText::new("まだ認識履歴はありません。").color(TEXT_MUTED));
                });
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
                hotkey: String::new(),
                left_handed: false,
                input_mode: String::new(),
                vad_enabled: false,
                auto_paste: false,
                show_hud: false,
                minimize_to_tray: true,
                auto_stop_silence_ms: 0,
                selected_model_id: String::new(),
                cfg_sync_version: 0,
                vocab_sync_version: 0,
            });

        if snap.cfg_sync_version > self.seen_cfg_sync {
            self.seen_cfg_sync = snap.cfg_sync_version;
            self.cfg = config::load_or_create_config(&self.config_path);
            if let Some(tray) = &self.tray_icon {
                tray.set_minimize_to_tray(self.cfg.minimize_to_tray);
            }
        }
        if let Some(tray) = &self.tray_icon {
            let (st_label, _) = status_display(&snap.status);
            tray.set_tooltip(&format!("CodeVoiceInput — {st_label}"));
        }
        if snap.vocab_sync_version > self.seen_vocab_sync {
            self.seen_vocab_sync = snap.vocab_sync_version;
            let mgr = VocabManager::load_or_create(&self.vocab_path, false, &[]);
            self.vocab_editor = mgr.data;
            self.preview_vocab.update_data(self.vocab_editor.clone());
        }

        if snap.status == "recording" {
            ctx.request_repaint_after(Duration::from_millis(33));
        } else if snap.status == "loading" || snap.status == "transcribing" || snap.status == "downloading" {
            ctx.request_repaint_after(Duration::from_millis(120));
        }

        let sidebar_frame = egui::Frame::NONE
            .fill(BG_SIDEBAR)
            .stroke(egui::Stroke::new(1.0, BORDER_SUBTLE))
            .inner_margin(egui::Margin::symmetric(14, 14));
        egui::Panel::left("nav")
            .resizable(false)
            .exact_size(220.0)
            .frame(sidebar_frame)
            .show(ui, |ui| {
                self.render_sidebar(ui, &snap);
            });

        let central_frame = egui::Frame::NONE
            .fill(BG_CANVAS)
            .inner_margin(egui::Margin::same(16));
        egui::CentralPanel::default()
            .frame(central_frame)
            .show(ui, |ui| match self.tab {
                Tab::Main => self.render_main_tab(ui, &snap),
                Tab::ModelGpu => self.render_model_gpu_tab(ui, &snap),
                Tab::Vocab => self.render_vocab_tab(ui, &snap),
                Tab::History => self.render_history_tab(ui, &snap),
            });
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.shutting_down.store(true, Ordering::Relaxed);
        if let Some(tray) = &mut self.tray_icon {
            tray.stop();
        }
        if let Some(hook) = &mut self.hotkey_hook {
            hook.stop();
        }
        let _ = self.cmd_tx.send(WorkerCmd::Shutdown);
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_config_patch(cfg: &mut AppConfig, patch: &serde_json::Value) -> Result<(), String> {
    let Some(obj) = patch.as_object() else {
        return Err("config patch must be a JSON object".to_string());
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
    if let Some(v) = obj.get("paste_delay_ms").and_then(|v| v.as_u64()) {
        cfg.paste_delay_ms = v;
    }
    if let Some(v) = obj.get("restore_clipboard_delay_ms").and_then(|v| v.as_u64()) {
        cfg.restore_clipboard_delay_ms = v;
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
    if let Some(v) = obj.get("auto_stop_silence_ms").and_then(|v| v.as_u64()) {
        cfg.auto_stop_silence_ms = v;
    }
    if let Some(v) = obj.get("max_record_seconds").and_then(|v| v.as_u64()) {
        cfg.max_record_seconds = v;
    }
    if let Some(v) = obj.get("selected_model_id").and_then(|v| v.as_str()) {
        cfg.selected_model_id = v.trim().to_string();
    }
    if let Some(v) = obj.get("device").and_then(|v| v.as_str()) {
        cfg.device = v.trim().to_string();
    }
    if let Some(v) = obj.get("language").and_then(|v| v.as_str()) {
        cfg.language = v.trim().to_string();
    }
    if let Some(v) = obj.get("vad_enabled").and_then(|v| v.as_bool()) {
        cfg.vad_enabled = v;
    }
    if let Some(v) = obj.get("vad_threshold").and_then(|v| v.as_f64()) {
        cfg.vad_threshold = v.clamp(0.05, 0.95);
    }
    if let Some(v) = obj.get("keywords_alpha").and_then(|v| v.as_f64()) {
        cfg.keywords_alpha = v.clamp(0.0, 10.0);
    }
    if let Some(v) = obj.get("keywords_guard").and_then(|v| v.as_bool()) {
        cfg.keywords_guard = v;
    }
    if let Some(v) = obj.get("auto_unload_seconds").and_then(|v| v.as_u64()) {
        cfg.auto_unload_seconds = v;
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
    cmd_tx_ipc: Sender<WorkerCmd>,
    ctx: egui::Context,
    shutting_down: Arc<AtomicBool>,
) {
    let elevated = win32_io::is_process_elevated();
    let ipc_server = {
        let shared_ipc = Arc::clone(&shared);
        let tx_ipc = cmd_tx_ipc.clone();
        match IpcServer::start(&root, elevated, move |op, params| match op {
            "get_status" => {
                let st = shared_ipc.lock().map_err(|_| "state lock poisoned".to_string())?;
                Ok(serde_json::json!({
                    "running": true,
                    "elevated": elevated,
                    "pid": std::process::id(),
                    "status": st.status,
                    "backend_badge": st.backend_badge,
                    "library_version": st.library_version,
                    "active_model_id": st.active_model_id,
                    "active_device": st.active_device,
                    "vad_available": st.vad_available,
                    "target_window_title": st.target_window_title,
                    "last_target_hwnd": format!("0x{:x}", st.last_target_hwnd),
                    "last_text": st.last_text,
                    "last_raw": st.last_raw,
                    "last_audio_sec": st.last_audio_sec,
                    "last_infer_ms": st.last_infer_ms,
                    "last_vad_regions": st.last_vad_regions,
                    "last_error": st.last_error,
                    "scanned_repos_count": st.scanned_repos_count,
                    "hotkey": st.hotkey,
                    "left_handed": st.left_handed,
                    "input_mode": st.input_mode,
                    "vad_enabled": st.vad_enabled,
                    "auto_paste": st.auto_paste,
                    "show_hud": st.show_hud,
                    "minimize_to_tray": st.minimize_to_tray,
                    "auto_stop_silence_ms": st.auto_stop_silence_ms,
                    "selected_model_id": st.selected_model_id,
                }))
            }
            "start_recording" => {
                let (rtx, rrx) = mpsc::channel();
                tx_ipc
                    .send(WorkerCmd::IpcStartRecord(rtx))
                    .map_err(|_| "worker unavailable".to_string())?;
                rrx.recv_timeout(Duration::from_secs(10))
                    .map_err(|_| "start_recording timed out".to_string())?
            }
            "stop_recording" => {
                let wait = params.get("wait").and_then(|v| v.as_bool()).unwrap_or(true);
                let (rtx, rrx) = mpsc::channel();
                tx_ipc
                    .send(WorkerCmd::IpcStopRecord { wait, reply: rtx })
                    .map_err(|_| "worker unavailable".to_string())?;
                rrx.recv_timeout(Duration::from_secs(90))
                    .map_err(|_| "stop_recording timed out".to_string())?
            }
            "cancel_recording" => {
                let (rtx, rrx) = mpsc::channel();
                tx_ipc
                    .send(WorkerCmd::IpcCancelRecord(rtx))
                    .map_err(|_| "worker unavailable".to_string())?;
                rrx.recv_timeout(Duration::from_secs(10))
                    .map_err(|_| "cancel_recording timed out".to_string())?
            }
            "load_model" => {
                let model_id = params
                    .get("model_id")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
                    .ok_or_else(|| "missing model_id".to_string())?;
                let (rtx, rrx) = mpsc::channel();
                tx_ipc
                    .send(WorkerCmd::IpcLoadModel { model_id, reply: rtx })
                    .map_err(|_| "worker unavailable".to_string())?;
                rrx.recv_timeout(Duration::from_secs(90))
                    .map_err(|_| "load_model timed out".to_string())?
            }
            "unload_model" => {
                let (rtx, rrx) = mpsc::channel();
                tx_ipc
                    .send(WorkerCmd::IpcUnloadModel(rtx))
                    .map_err(|_| "worker unavailable".to_string())?;
                rrx.recv_timeout(Duration::from_secs(15))
                    .map_err(|_| "unload_model timed out".to_string())?
            }
            "update_config" => {
                let (rtx, rrx) = mpsc::channel();
                tx_ipc
                    .send(WorkerCmd::IpcUpdateConfig {
                        patch: params,
                        reply: rtx,
                    })
                    .map_err(|_| "worker unavailable".to_string())?;
                rrx.recv_timeout(Duration::from_secs(10))
                    .map_err(|_| "update_config timed out".to_string())?
            }
            "reload_vocab" => {
                let (rtx, rrx) = mpsc::channel();
                tx_ipc
                    .send(WorkerCmd::IpcReloadVocab(rtx))
                    .map_err(|_| "worker unavailable".to_string())?;
                rrx.recv_timeout(Duration::from_secs(10))
                    .map_err(|_| "reload_vocab timed out".to_string())?
            }
            "rescan_dirs" => {
                let (rtx, rrx) = mpsc::channel();
                tx_ipc
                    .send(WorkerCmd::IpcRescanDirs(rtx))
                    .map_err(|_| "worker unavailable".to_string())?;
                rrx.recv_timeout(Duration::from_secs(15))
                    .map_err(|_| "rescan_dirs timed out".to_string())?
            }
            "paste_text" => {
                let text = params
                    .get("text")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
                    .ok_or_else(|| "missing text".to_string())?;
                let restore_clipboard = params.get("restore_clipboard").and_then(|v| v.as_bool());
                let (rtx, rrx) = mpsc::channel();
                tx_ipc
                    .send(WorkerCmd::IpcPasteText {
                        text,
                        restore_clipboard,
                        reply: rtx,
                    })
                    .map_err(|_| "worker unavailable".to_string())?;
                rrx.recv_timeout(Duration::from_secs(15))
                    .map_err(|_| "paste_text timed out".to_string())?
            }
            other => Err(format!("unknown IPC op: {other}")),
        }) {
            Ok(srv) => {
                append_history_log(
                    &log_path,
                    &format!(
                        "IPC server listening on 127.0.0.1:{} (elevated={elevated})",
                        srv.endpoint.port
                    ),
                );
                Some(srv)
            }
            Err(e) => {
                append_history_log(&log_path, &format!("ERROR starting IPC server: {e}"));
                None
            }
        }
    };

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
                    "Engine initialized: speech.cpp {} | {} | SileroVAD={} | Elevated={}",
                    e.library_version,
                    e.backend.badge_text(None),
                    e.has_vad(),
                    win32_io::is_process_elevated()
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
                        } else if cfg.hotkey.eq_ignore_ascii_case("rctrl") {
                            "右Ctrlで停止"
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
                    vad_regions,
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
                let raw_trimmed = out.text.trim();
                let raw_log = if !raw_trimmed.is_empty() && raw_trimmed != final_text {
                    format!(" | RAW: {raw_trimmed}")
                } else {
                    String::new()
                };
                append_history_log(
                    log_path,
                    &format!(
                        "OK ({dur:.2}s, {:.0}ms, paste={pasted}, target=0x{target_hwnd:x}{vad_log}): {final_text}{raw_log}",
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
                if let Ok(mut st) = shared.lock() {
                    st.hotkey = cfg.hotkey.clone();
                    st.left_handed = cfg.left_handed;
                    st.input_mode = cfg.input_mode.clone();
                    st.vad_enabled = cfg.vad_enabled;
                    st.auto_paste = cfg.auto_paste;
                    st.show_hud = cfg.show_hud;
                    st.minimize_to_tray = cfg.minimize_to_tray;
                    st.auto_stop_silence_ms = cfg.auto_stop_silence_ms;
                    st.selected_model_id = cfg.selected_model_id.clone();
                }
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
            Ok(WorkerCmd::IpcStartRecord(reply)) => {
                if recorder.is_recording() {
                    let _ = reply.send(Ok(serde_json::json!({ "status": "already_recording" })));
                } else {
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
                    if recorder.is_recording() {
                        let _ = reply.send(Ok(serde_json::json!({ "status": "recording" })));
                    } else {
                        let err = shared
                            .lock()
                            .map(|s| s.last_error.clone())
                            .unwrap_or_else(|_| "failed to start recording".to_string());
                        let _ = reply.send(Err(err));
                    }
                }
            }
            Ok(WorkerCmd::IpcStopRecord { wait, reply }) => {
                if !recorder.is_recording() {
                    let _ = reply.send(Ok(serde_json::json!({ "status": "not_recording" })));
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
                    last_activity = Instant::now();
                    if wait {
                        let val = shared
                            .lock()
                            .map(|st| {
                                serde_json::json!({
                                    "status": st.status,
                                    "text": st.last_text,
                                    "raw_text": st.last_raw,
                                    "audio_sec": st.last_audio_sec,
                                    "infer_ms": st.last_infer_ms,
                                    "vad_regions": st.last_vad_regions,
                                    "error": st.last_error,
                                })
                            })
                            .unwrap_or_else(|_| serde_json::json!({ "status": "ready" }));
                        let _ = reply.send(Ok(val));
                    } else {
                        let _ = reply.send(Ok(serde_json::json!({ "status": "stopped" })));
                    }
                }
            }
            Ok(WorkerCmd::IpcCancelRecord(reply)) => {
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
                    let _ = reply.send(Ok(serde_json::json!({ "status": "cancelled" })));
                } else {
                    let _ = reply.send(Ok(serde_json::json!({ "status": "not_recording" })));
                }
            }
            Ok(WorkerCmd::IpcLoadModel { model_id, reply }) => {
                load_selected(&mut engine, &cfg, &model_id, &shared, &log_path, &ctx);
                last_activity = Instant::now();
                let res = shared
                    .lock()
                    .map(|st| {
                        if st.active_model_id.as_deref() == Some(model_id.as_str()) {
                            Ok(serde_json::json!({
                                "status": st.status,
                                "active_model_id": st.active_model_id,
                                "active_device": st.active_device,
                                "backend_badge": st.backend_badge,
                            }))
                        } else {
                            Err(if st.last_error.is_empty() {
                                format!("failed to load model {model_id}")
                            } else {
                                st.last_error.clone()
                            })
                        }
                    })
                    .unwrap_or_else(|_| Err("state lock error".to_string()));
                let _ = reply.send(res);
            }
            Ok(WorkerCmd::IpcUnloadModel(reply)) => {
                if recorder.is_recording() {
                    let _ = reply.send(Err("cannot unload model while recording".to_string()));
                } else if let Some(eng) = engine.as_mut() {
                    eng.unload_model();
                    let badge = eng.backend.badge_text(None);
                    if let Ok(mut st) = shared.lock() {
                        st.status = "unloaded".to_string();
                        st.active_model_id = None;
                        st.active_device = None;
                        st.model_caps = (false, false, false);
                        st.backend_badge = badge;
                    }
                    append_history_log(&log_path, "Model unloaded via MCP (VRAM freed)");
                    ctx.request_repaint();
                    let _ = reply.send(Ok(serde_json::json!({ "status": "unloaded" })));
                } else {
                    let _ = reply.send(Err("engine unavailable".to_string()));
                }
            }
            Ok(WorkerCmd::IpcUpdateConfig { patch, reply }) => {
                match apply_config_patch(&mut cfg, &patch) {
                    Ok(()) => {
                        let _ = config::save_config(&cfg_path, &cfg);
                        win32_io::update_hook_config(&cfg.hotkey, &cfg.input_mode, cfg.swallow_hotkey);
                        if !cfg.show_hud {
                            if let Some(h) = &hud {
                                h.hide();
                            }
                        }
                        if cfg.auto_scan_enabled {
                            vocab.rescan_dirs(&cfg.auto_scan_dirs);
                        } else {
                            vocab.scanned_repos.clear();
                        }
                        if let Ok(mut st) = shared.lock() {
                            st.scanned_repos_count = vocab.scanned_repos.len();
                            st.hotkey = cfg.hotkey.clone();
                            st.left_handed = cfg.left_handed;
                            st.input_mode = cfg.input_mode.clone();
                            st.vad_enabled = cfg.vad_enabled;
                            st.auto_paste = cfg.auto_paste;
                            st.show_hud = cfg.show_hud;
                            st.minimize_to_tray = cfg.minimize_to_tray;
                            st.auto_stop_silence_ms = cfg.auto_stop_silence_ms;
                            st.selected_model_id = cfg.selected_model_id.clone();
                            st.cfg_sync_version = st.cfg_sync_version.wrapping_add(1);
                        }
                        ctx.request_repaint();
                        let val = serde_json::to_value(&cfg).unwrap_or(serde_json::Value::Null);
                        let _ = reply.send(Ok(val));
                    }
                    Err(e) => {
                        let _ = reply.send(Err(e));
                    }
                }
            }
            Ok(WorkerCmd::IpcReloadVocab(reply)) => {
                let reloaded = vocab.force_reload();
                if let Ok(mut st) = shared.lock() {
                    st.vocab_sync_version = st.vocab_sync_version.wrapping_add(1);
                }
                ctx.request_repaint();
                let _ = reply.send(Ok(serde_json::json!({
                    "reloaded": reloaded,
                    "prompt_terms": vocab.data.initial_prompt_terms.len(),
                    "extra_hotwords": vocab.data.extra_hotwords.len(),
                    "replacements": vocab.data.replacements.len(),
                    "regex_rules": vocab.data.regex_replacements.len(),
                    "blocklist": vocab.data.hallucination_blocklist.len(),
                })));
            }
            Ok(WorkerCmd::IpcRescanDirs(reply)) => {
                let disk_cfg = config::load_or_create_config(&cfg_path);
                cfg.auto_scan_enabled = disk_cfg.auto_scan_enabled;
                cfg.auto_scan_dirs = disk_cfg.auto_scan_dirs;
                if cfg.auto_scan_enabled {
                    vocab.rescan_dirs(&cfg.auto_scan_dirs);
                } else {
                    vocab.scanned_repos.clear();
                }
                if let Ok(mut st) = shared.lock() {
                    st.scanned_repos_count = vocab.scanned_repos.len();
                    st.cfg_sync_version = st.cfg_sync_version.wrapping_add(1);
                }
                ctx.request_repaint();
                let _ = reply.send(Ok(serde_json::json!({
                    "gui_synced": true,
                    "auto_scan_enabled": cfg.auto_scan_enabled,
                    "auto_scan_dirs": cfg.auto_scan_dirs,
                    "scanned_repos_count": vocab.scanned_repos.len(),
                    "scanned_repos": vocab.scanned_repos,
                })));
            }
            Ok(WorkerCmd::IpcPasteText {
                text,
                restore_clipboard,
                reply,
            }) => {
                refresh_target_window(&mut last_external_hwnd, &shared);
                let restore = restore_clipboard.unwrap_or(cfg.restore_clipboard);
                let ok = win32_io::paste_text_to_target(
                    &text,
                    last_external_hwnd,
                    restore,
                    cfg.paste_delay_ms,
                    cfg.restore_clipboard_delay_ms,
                );
                let _ = reply.send(Ok(serde_json::json!({
                    "pasted": ok,
                    "target_hwnd": format!("0x{last_external_hwnd:x}"),
                })));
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
                            } else if cfg.hotkey.eq_ignore_ascii_case("rctrl") {
                                "右Ctrlで停止"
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

                    let should_cap = cfg.max_record_seconds > 0 && elapsed >= cfg.max_record_seconds as f32;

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
    if let Some(mut srv) = ipc_server {
        srv.stop();
    }
    if let Some(mut eng) = engine {
        eng.unload_model();
    }
}

pub fn run_gui(root: PathBuf) -> Result<(), String> {
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1060.0, 720.0])
        .with_min_inner_size([860.0, 600.0])
        .with_title("CodeVoiceInput (Rust + CUDA FlashAttention)");
    if let Some(icon) = load_window_icon() {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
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
