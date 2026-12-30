#![cfg_attr(all(target_os = "windows", not(debug_assertions)), windows_subsystem = "windows")]

use code_voice_input::{audio_in, config, hud, speech_asr, tray, ui, vocab, win32_io};

use std::path::PathBuf;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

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

fn run_self_test(root: &PathBuf) -> i32 {
    let mut failures: Vec<String> = Vec::new();
    let mut check = |name: &str, ok: bool, detail: String| {
        println!("[{}] {} :: {}", if ok { "PASS" } else { "FAIL" }, name, detail);
        if !ok {
            failures.push(format!("{name}: {detail}"));
        }
    };

    // 1. 64-bit INPUT struct size
    let input_sz = win32_io::input_struct_size();
    check("1. Win32 INPUT size", input_sz == 40, format!("size_of::<INPUT>()={input_sz}"));

    // 2. speech-cuda runtime + CUDA0 + FlashAttention
    let engine_res = speech_asr::SpeechAsrEngine::new(root);
    let mut engine = match engine_res {
        Ok(e) => {
            let has_cuda = e.devices.iter().any(|d| d.name.to_ascii_lowercase().contains("cuda"));
            let ok = e.backend.is_cuda && e.backend.flash_attention && has_cuda;
            check(
                "2. speech-cuda FlashAttention runtime",
                ok,
                format!(
                    "version={}, badge={}, devices={}",
                    e.library_version,
                    e.backend.badge_text(None),
                    e.devices.len()
                ),
            );
            Some(e)
        }
        Err(err) => {
            check("2. speech-cuda FlashAttention runtime", false, err);
            None
        }
    };

    // 3. Vocab postprocess + prompt-echo guard
    let cfg = config::load_or_create_config(&root.join("config.json"));
    let vocab = vocab::VocabManager::load_or_create(
        &root.join("vocab.json"),
        cfg.auto_scan_enabled,
        &cfg.auto_scan_dirs,
    );
    let r1 = vocab.postprocess("縫着に関するパージ機能を削除して");
    let r2 = vocab.postprocess("コンフィーUIとフォトクラフトのギットハブにプッシュして");
    let r3 = vocab.postprocess("ご視聴ありがとうございました。");
    let r4 = vocab.postprocess("ラスト版を作って");
    let r5 = vocab.postprocess("救援イメージ ロラローダ");
    let r6 = vocab.postprocess("RUST で書かれている");
    let r7 = vocab.postprocess("ヌンチャクとQwenImageローダーとRUSTのテスト。");
    let r8 = vocab.postprocess("求援イメージとLoRA Loaderとラストのテスト。");
    let r9 = vocab.postprocess("ルストで最後のラストを修正して");
    let prompt = vocab.build_prompt();
    let r_echo = vocab.postprocess(&prompt);
    let keywords = vocab.build_keywords();
    let ok_vocab = r1 == "Nunchakuに関するパージ機能を削除して"
        && r2 == "ComfyUIとPhotoCraftのGitHubにプッシュして"
        && r3.is_empty()
        && r4 == "Rust版を作って"
        && r5 == "QwenImage LoRA Loader"
        && r6 == "Rust で書かれている"
        && (r7 == "NunchakuとQwenImageLoaderとRustのテスト。"
            || r7 == "NunchakuとQwenImageローダーとRustのテスト。")
        && r8 == "QwenImageとLoRA LoaderとRustのテスト。"
        && r9 == "Rustで最後のラストを修正して"
        && r_echo.is_empty();
    check(
        "3. Vocab postprocess + echo guard",
        ok_vocab,
        format!(
            "r1={r1:?}, r4={r4:?}, r5={r5:?}, r6={r6:?}, r7={r7:?}, r8={r8:?}, r9={r9:?}, echo={r_echo:?}, repos={}, prompt_len={}",
            vocab.scanned_repos.len(),
            prompt.chars().count()
        ),
    );

    // 4. Clipboard roundtrip + restore
    let orig_cb = win32_io::get_clipboard_text();
    let sentinel = "CodeVoiceInput_Rust_テスト_Nunchaku_日本語_123";
    let wrote = win32_io::set_clipboard_text(sentinel);
    let read_back = win32_io::get_clipboard_text();
    if let Some(prev) = orig_cb {
        win32_io::set_clipboard_text(&prev);
    }
    check(
        "4. Win32 UTF-16 clipboard roundtrip",
        wrote && read_back.as_deref() == Some(sentinel),
        format!("wrote={wrote}, match={}", read_back.as_deref() == Some(sentinel)),
    );

    // 5. WinMM microphone enumeration, capture & trim_silence
    let devs = audio_in::list_input_devices();
    let mut rec = audio_in::AudioRecorder::new();
    match rec.start(cfg.mic_device.as_deref()) {
        Ok(()) => {
            thread::sleep(Duration::from_millis(280));
            let (samples, dur, rms) = rec.stop();
            // Synthetic silence + tone + silence trimming test
            let mut synth = vec![0.0f32; 8000]; // 0.5s silence
            synth.extend(std::iter::repeat(0.05f32).take(4000)); // 0.25s active
            synth.extend(std::iter::repeat(0.0f32).take(8000)); // 0.5s silence
            let trimmed = audio_in::trim_silence(&synth, 16_000, 0.0005);
            let ok_trim = trimmed.len() >= 4000 && trimmed.len() < synth.len();
            let ok = dur >= 0.1 && !samples.is_empty() && ok_trim;
            check(
                "5. winmm capture + trim_silence",
                ok,
                format!(
                    "devices={}, dur={dur:.3}s, rms={rms:.6}, trim={}->{}",
                    devs.len(),
                    synth.len(),
                    trimmed.len()
                ),
            );
        }
        Err(err) => check("5. winmm capture + trim_silence", false, err),
    }

    // 6. WH_KEYBOARD_LL hook start/stop (lctrl PTT, then rctrl Toggle sequentially)
    let mut hook_ok = true;
    let mut hook_detail = String::new();
    for (hk, mode) in [("lctrl", "push_to_talk"), ("rctrl", "toggle")] {
        let (tx, _rx) = mpsc::channel();
        match win32_io::GlobalHotkeyHook::start(hk, mode, true, tx) {
            Ok(mut hook) => {
                thread::sleep(Duration::from_millis(60));
                hook.stop();
            }
            Err(err) => {
                hook_ok = false;
                hook_detail = format!("{hk}/{mode}: {err}");
                break;
            }
        }
    }
    if hook_ok {
        hook_detail = "lctrl PTT + rctrl Toggle started and stopped cleanly".to_string();
    }
    check("6. WH_KEYBOARD_LL hook (lctrl + rctrl)", hook_ok, hook_detail);

    // 7. Floating HUD overlay + System tray lifecycle
    let mut ui_ext_ok = true;
    let mut ui_ext_detail = Vec::new();
    match hud::FloatingHud::start() {
        Ok(mut overlay) => {
            overlay.update(hud::HudState::Recording {
                rms: 0.03,
                elapsed_sec: 1.2,
                hint: "離すと自動入力".to_string(),
            });
            thread::sleep(Duration::from_millis(80));
            overlay.update(hud::HudState::Done {
                preview: "テスト完了".to_string(),
            });
            thread::sleep(Duration::from_millis(80));
            overlay.hide();
            overlay.stop();
            ui_ext_detail.push("HUD ok".to_string());
        }
        Err(err) => {
            ui_ext_ok = false;
            ui_ext_detail.push(format!("HUD err={err}"));
        }
    }
    let (tray_tx, _tray_rx) = mpsc::channel();
    match tray::TrayIcon::start(false, tray_tx, None) {
        Ok(mut icon) => {
            icon.set_tooltip("CodeVoiceInput — テスト");
            thread::sleep(Duration::from_millis(80));
            icon.stop();
            ui_ext_detail.push("Tray ok".to_string());
        }
        Err(err) => {
            ui_ext_ok = false;
            ui_ext_detail.push(format!("Tray err={err}"));
        }
    }
    check("7. Floating HUD + System tray", ui_ext_ok, ui_ext_detail.join(", "));

    // 8. Silero VAD v6.2 (CPU, 0 VRAM)
    if let Some(eng) = engine.as_ref() {
        if eng.has_vad() {
            let silence = vec![0.0f32; 16_000];
            match eng.detect_speech_regions(&silence, 16_000, cfg.vad_threshold, 120) {
                Ok(regions) => {
                    check(
                        "8. Silero VAD v6.2 (CPU)",
                        regions.is_empty(),
                        format!("loaded=true, silence_regions={}", regions.len()),
                    );
                }
                Err(e) => check("8. Silero VAD v6.2 (CPU)", false, e),
            }
        } else {
            check("8. Silero VAD v6.2 (CPU)", false, "silero-vad GGUF not loaded".to_string());
        }
    } else {
        check("8. Silero VAD v6.2 (CPU)", false, "engine unavailable".to_string());
    }

    // 9. Real CUDA FlashAttention ASR (Qwen3-ASR 1.7B Prompt + Haas-ASR JA Keywords Direct Boost)
    if let Some(eng) = engine.as_mut() {
        let mut asr_ok = true;
        let mut details = Vec::new();
        for (model_id, expect_cpu, expect_prompt, expect_kw) in [
            ("qwen3-asr-1.7b:q8_0", false, true, false),
            ("haas-ja-v1.0:q8_0", true, false, true),
        ] {
            let entry = speech_asr::find_catalog_entry(model_id);
            let model_path = entry.and_then(|e| {
                speech_asr::resolve_model_file(&root.join("models"), e, &cfg.model_paths)
            });
            match model_path {
                Some(path) => match eng.load_model(model_id, &path, "auto") {
                    Ok(dev) => {
                        let dummy = vec![0.0f32; 16_000];
                        match eng.transcribe(
                            &dummy,
                            16_000,
                            &cfg.language,
                            &prompt,
                            &keywords,
                            cfg.keywords_alpha,
                            cfg.keywords_guard,
                        ) {
                            Ok(out) => {
                                let filtered = vocab.postprocess(&out.text);
                                eng.unload_model();
                                let dev_ok = if expect_cpu {
                                    dev.eq_ignore_ascii_case("cpu")
                                } else {
                                    dev.to_ascii_lowercase().contains("cuda")
                                };
                                let one_ok = dev_ok
                                    && !eng.is_loaded()
                                    && (!expect_prompt || out.used_prompt)
                                    && (!expect_kw || out.used_keywords);
                                asr_ok &= one_ok;
                                details.push(format!(
                                    "{model_id}({dev},{:.0}ms,prompt={},kw={},filtered={filtered:?})",
                                    out.infer_ms, out.used_prompt, out.used_keywords
                                ));
                            }
                            Err(e) => {
                                eng.unload_model();
                                asr_ok = false;
                                details.push(format!("{model_id}:transcribe_err={e}"));
                            }
                        }
                    }
                    Err(e) => {
                        asr_ok = false;
                        details.push(format!("{model_id}:load_err={e}"));
                    }
                },
                None => {
                    asr_ok = false;
                    details.push(format!("{model_id}:missing"));
                }
            }
        }
        check(
            "9. CUDA FlashAttention ASR (Prompt + Keywords)",
            asr_ok,
            details.join(" | "),
        );
    } else {
        check("9. CUDA FlashAttention ASR (Prompt + Keywords)", false, "engine unavailable".to_string());
    }

    if failures.is_empty() {
        println!("\nALL 9 RUST SELF-TEST CHECKS PASSED");
        0
    } else {
        eprintln!("\nSELF-TEST FAILED ({} error(s))", failures.len());
        1
    }
}

fn main() {
    let root = app_root();
    let args: Vec<String> = std::env::args().skip(1).collect();

    if args.iter().any(|a| a == "--self-test") {
        std::process::exit(run_self_test(&root));
    }

    if args.first().map(|s| s.as_str()) == Some("devices") {
        match speech_asr::SpeechAsrEngine::new(&root) {
            Ok(e) => {
                println!("speech.cpp {}", e.library_version);
                println!("Backend: {}", e.backend.badge_text(None));
                for d in &e.devices {
                    println!(
                        "{}\t{}\t{}\t{:.1} GB total / {:.1} GB free",
                        d.name,
                        d.kind,
                        d.description,
                        d.total_bytes as f64 / 1e9,
                        d.free_bytes as f64 / 1e9
                    );
                }
            }
            Err(err) => {
                eprintln!("Error: {err}");
                std::process::exit(1);
            }
        }
        return;
    }

    let _mutex = match win32_io::SingleInstanceMutex::acquire("Local\\CodeVoiceInputRust_SingleInstance_Mutex") {
        Ok(Some(m)) => m,
        Ok(None) => return,
        Err(e) => {
            eprintln!("Mutex error: {e}");
            return;
        }
    };

    if let Err(e) = ui::run_gui(root) {
        eprintln!("GUI error: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn self_test_suite() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        assert_eq!(run_self_test(&root), 0);
    }
}
