# Changelog

<table align="center">
  <tr>
    <td align="center" bgcolor="#3478ca" width="88" height="36"><font color="#ffffff"><b>EN</b></font></td>
    <td align="center" bgcolor="#e5e7eb" width="88" height="36"><a href="ja/CHANGELOG.md"><font color="#4b5563"><b>日本語</b></font></a></td>
  </tr>
</table>

<p align="center"><a href="README.md">← Back to README</a></p>

All notable changes to **CodeVoiceInput-Rust** are documented in this file.

---

## [v1.0.4](https://github.com/ussoewwin/CodeVoiceInput-Rust/releases/tag/v1.0.4) — 2027-01-02

### Generic Spoken Decimals, Compound Kanji Numbers & Zero-to-Running Setup Docs
- Added `parse_spoken_fraction()` and extended `normalize_spoken_versions()` in `src/vocab.rs` for arbitrary-length spoken decimals (`零点九五 → 0.95`, `零点零零一二五 → 0.00125`, `ゼロ点八七五 → 0.875`, `ゼロ点ゼロファイブ → 0.05`, `一点二五 → 1.25`, `三点一四一五九 → 3.14159`) while preserving ordinary prose (`零点を取った`, `一点だけ確認します`, `一点二だけ確認`).
- Added `normalize_kanji_numbers()` in `src/vocab.rs` for place-value Kanji numbers containing `百`, `千`, or `万` up to `9999万9999` (`三百二十五 → 325`, `千二百三十四 → 1234`, `四千九十六 → 4096`, `一万二千三百四十五 → 12345`, `一千万 → 10000000`), with idiom guards (`八百屋`, `八百長`, `百科`, `百均`, `千葉`, `万死`, `千万`, `何百`, `数千`), bare-unit context guards (`サイズを百に変更 → サイズを100に変更`), and `kanji_number` trace steps in `postprocess_with_trace()`.
- Reordered `postprocess_with_trace()` so spoken-version and Kanji-number normalizers run before literal and regex replacements (preventing shorter legacy numeric entries in `vocab.json` from splitting longer spoken numbers) and added katakana version keywords (`クーダ`, `パイトーチ`, `パイソン`, `トーチ`) to `has_version_prefix()`.
- Added 2 unit tests in `src/vocab.rs` (9 library unit tests total) and 2 `test_vocab` checks in `code-voice-input-mcp.exe --self-test`.
- Reorganized EN/JA READMEs (`README.md`, `ja/README.md`) for clean-PC setup: separated bundled items, mandatory requirements (Windows 10/11 x64, Visual C++ 2015–2022 Redistributable x64 `VCRUNTIME140.dll`, OpenGL, microphone, RAM, ~143 MB tracked files + model storage, UAC elevation), 3 execution modes (RTX 50 CUDA 13 with `cublas64_13.dll` / `cublasLt64_13.dll` / `cudart64_13.dll`, Vulkan fallback, CPU-only 0 MB VRAM), and optional source-build tools (Visual Studio Build Tools + Windows SDK `rc.exe`).
- Rewrote Quick Start as a step-by-step zero-to-running guide covering `Code → Download ZIP` / `git clone`, direct `code-voice-input.exe` launch (with SmartScreen and VBScript notes), unloaded first-run state / CPU-only `Haas-ASR JA v1.0` selection, universal `.\runtime\speech\speech.exe pull silero-vad`, troubleshooting table (including Windows Microphone privacy), and standardized `mcp_config.json` path (`C:\Tools\CodeVoiceInput-Rust`).

---

## [v1.0.3](https://github.com/ussoewwin/CodeVoiceInput-Rust/releases/tag/v1.0.3) — 2026-12-30

### System Tray Minimize, Single-Pass Vocab & MCP Tooling (18 Tools)
- Added a pure Win32 notification-area **System Tray** (`src/tray.rs`, `Shell_NotifyIconW`, zero new external crates) with `minimize_to_tray` enabled by default (`config.json` and GUI toggle), hiding minimized windows via `SW_HIDE`, restoring on left-click, providing a right-click context menu (Show / Toggle Record / Release VRAM / Exit), and handling `TaskbarCreated` re-registration.
- Added `find_self_main_hwnd()` and `post_close_window()` in `src/win32_io.rs` for clean tray hide/restore/exit lifecycle management.
- Exported `DEFAULT_PROMPT_TERM_LIMIT = 35` in `src/vocab.rs` with `active_prompt_terms()` and `truncated_prompt_terms()`. Updated `edit_vocab` to promote newly added `add_prompt_terms` to the front by default (`promote_to_front: true`), and exposed `prompt_term_limit`, `active_prompt_terms_used`, `prompt_terms_truncated`, and `prompt_truncation_warning` in `get_vocab` / `edit_vocab`.
- Replaced sequential literal `text.replace` loops in `src/vocab.rs` with a single-pass longest-match alternation `Regex` (with manual scanner fallback), preventing cascading substitutions across rules (e.g., `ダウンローダー` is preserved while `HSWQローダー` converts to `HSWQLoader`).
- Added `auto_scan_enabled` and `auto_scan_dirs` support to MCP `update_config`, fixed missing live `minimize_to_tray` sync in `IpcUpdateConfig`, and added the **`rescan_dirs`** IPC op and MCP tool (with standalone fallback when connected to an older GUI instance).
- Added `VocabTraceStep` and `VocabManager::postprocess_with_trace()` and exposed **`matched_rules`** trace output in `test_vocab` (`blocklist`, `prompt_echo`, `literal_guard`, `literal`, `regex`, `spoken_version`).
- Updated `history.log` logging in `src/ui.rs` to append ` | RAW: <raw>` whenever post-processing alters the transcription output.
- Added 1-generation **`vocab.prev.json`** backup creation before `VocabManager::save()` (gitignored `/vocab.prev.json`) and the **`restore_vocab_backup`** MCP tool (reversible swap + IPC force-reload), bringing the MCP server to **18 tools**.
- Added 4 unit tests in `src/vocab.rs`, `notify_icon_data_x64_size` in `src/tray.rs`, and extended `code-voice-input-mcp.exe --self-test` for 18 tools, `update_config` `auto_scan_*` schema, `matched_rules`, `prompt_term_limit`, and `rescan_dirs`.

---

## [v1.0.2](https://github.com/ussoewwin/CodeVoiceInput-Rust/releases/tag/v1.0.2) — 2026-12-30

### MCP Usability & Spoken Version Normalization
- Upgraded `edit_vocab` to support batch **`add_regex_rules`** (alongside backward-compatible `add_regex_rule`), upfront `RegexBuilder` syntax validation before saving, `(pattern, flags)` upsert deduplication, and removal/hotword/blocklist fields (`remove_regex_patterns`, `remove_prompt_terms`, `add_extra_hotwords`, `remove_extra_hotwords`, `add_blocklist`, `remove_blocklist`).
- Added `VocabManager::force_reload()` and switched IPC `IpcReloadVocab` to unconditional reload so rapid sequential `edit_vocab` calls never miss updates due to coarse NTFS `mtime` granularity.
- Added optional `query` substring filtering and section `totals` metadata to `get_vocab`, and optional `only_transcriptions` / `query` filtering to `get_history`.
- Enriched `list_models` with live `gui_running` / `loaded` / `active_device` fields and enriched live `get_status` with current hotkey/behavior settings (`hotkey`, `left_handed`, `input_mode`, `vad_enabled`, `auto_paste`, `show_hud`, `auto_stop_silence_ms`, `selected_model_id`).
- Implemented generic `vocab::normalize_spoken_versions()` to convert Japanese spoken semver and PEP 440 `.postN` suffixes (e.g., `一点三点一ポストツー → 1.3.1.post2`, `二点十五点零ポストワン → 2.15.0.post1`, `CUDA十三点五 → CUDA13.5`) with guards against false positives on ordinary prose (`一点だけ確認します`).
- Added unit tests for spoken version normalization (including UTF-8 char-boundary safety) and extended `code-voice-input-mcp.exe --self-test` to 11 checks.

---

## [v1.0.1](https://github.com/ussoewwin/CodeVoiceInput-Rust/releases/tag/v1.0.1) — 2026-12-30

### MCP Server & Authenticated Local IPC
- Refactored core modules into a shared library crate (`src/lib.rs`) producing two binaries:
  - `code-voice-input.exe`: elevated Windows GUI (`requireAdministrator` manifest + multi-size PE icon scoped strictly via `cargo:rustc-link-arg-bin=code-voice-input=...`).
  - `code-voice-input-mcp.exe`: non-elevated native Rust console-subsystem stdio **Model Context Protocol (MCP)** server (`JSON-RPC 2.0`, `2024-11-05` / `2025-03-26`) with zero new external dependencies.
- Added authenticated loopback NDJSON IPC (`src/ipc.rs`, `127.0.0.1:0`, non-HTTP with per-session random token in gitignored `ipc.json`) bridging the MCP server cleanly into the elevated GUI worker thread.
- Added 16 MCP tools (`get_status`, `list_models`, `load_model`, `unload_model`, `start_recording`, `stop_recording`, `cancel_recording`, `transcribe_wav`, `get_config`, `update_config`, `get_vocab`, `edit_vocab`, `test_vocab`, `get_history`, `paste_text`, `launch_gui`) with standalone fallback when the GUI is not running.
- Added a pure-Rust RIFF/WAVE reader (`audio_in::load_wav_mono_16k`, 16-bit PCM and 32-bit float, downmix + linear resample to 16 kHz) for `transcribe_wav`.
- Added live bidirectional config/vocab synchronization between IPC updates and the GUI (`cfg_sync_version` / `vocab_sync_version`).
- Added `code-voice-input-mcp.exe --self-test` and an IPC roundtrip/auth unit test.

---

## [v1.0.0](https://github.com/ussoewwin/CodeVoiceInput-Rust/releases/tag/v1.0.0) — 2026-12-30

Initial public release of **CodeVoiceInput-Rust**, a 100% native Rust (`eframe`/`egui`) Windows desktop voice input tool built for programming, technical writing, and local AI development workflows.

### Core ASR Engine & Runtimes
- Implemented as a single native Rust application with zero Python runtime dependency.
- Bundled **speech.cpp v0.19.0** (`speech.dll` C ABI) with two runtimes:
  - **CUDA FlashAttention runtime** (`runtime/speech-cuda/`, `GGML_CUDA_FA=ON`, `BF16` / `MMQ-Q8`, targeting `sm_120a`) with automatic discovery of system CUDA 13 DLLs (`cublas64_13.dll`, `cudart64_13.dll`).
  - **Vulkan / CPU fallback runtime** (`runtime/speech/`, SSE4.2 / AVX2 / AVX-512 auto-dispatch).
- Integrated neural **Silero VAD v6.2** on CPU (`0 MB` VRAM) via `speech_detect` to isolate active speech segments before transcription, with built-in RMS silence trimming fallback.
- Added catalog support for 5 GGUF models with SHA-256-verified downloads (`speech.exe pull`): `qwen3-asr-1.7b:q8_0` (default), `qwen3-asr-0.6b:q8_0`, `haas-ja-v1.0:q8_0`, `reazonspeech-v2:q8_0`, and `cohere-transcribe-2.0:q8_0`.
- Enabled automatic CPU routing for `haas-ja-v1.0:q8_0` (`0 MB` VRAM, ~53 ms typical inference).

### Global Hotkeys & Direct Auto-Input
- Implemented pure Win32 `WH_KEYBOARD_LL` global keyboard hooks with combo-safe **0.22 s hold-to-start / single-tap-to-stop** Toggle behavior and Push-to-Talk mode for both **`Left Ctrl`** and **`Right Ctrl`**, keeping standard shortcuts (`Ctrl+C`, `Ctrl+V`, `Ctrl+Z`, `Ctrl+A`, `Ctrl+S`) fully native.
- Added the **Left-handed (`左利き`)** checkbox (`left_handed` in `config.json`) to switch the recording control key between `Left Ctrl` and `Right Ctrl` with synchronized hotkey pills, UI hints, and floating HUD stop prompts.
- Supported alternative hotkeys: `Alt+Space`, `Ctrl+Shift+Space`, and `F9`.
- Added external foreground window tracking (`target_hwnd`), automatic focus restoration when stopping/re-pasting from the GUI, stepped hardware scan-code `SendInput` `Ctrl+V` (`MapVirtualKeyW`) for reliable Electron / Chromium / WebView2 pasting, and configurable UTF-16 clipboard backup and restore (`450 ms` default delay).
- Embedded a Windows UAC `requireAdministrator` application manifest (`assets/app.manifest` via `build.rs`, plus `runas` elevation in `start_gui.vbs`) so the app launches elevated by default for seamless UIPI compatibility with both standard and Administrator windows, and displays the runtime elevation state in the sidebar status card.

### GUI, Floating HUD & Branding
- Designed a 4-tab layered dark studio UI (`eframe 0.38.1` / `egui`) with a fixed `220 px` left sidebar, bundled `Zen Maru Gothic` Japanese fonts (`Medium` / `Bold`), and a `システム状態` status card featuring a one-click **VRAM 解放 (Release VRAM)** button plus idle auto-unload timer.
- Added a **48-bar mirrored live waveform visualizer** with monospace `RMS` readout, active target window indicator, 2-column shortcut and behavior option cards, and an expanding recognition result panel with `RAW:` diff view and quick action buttons.
- Added an always-on-top, non-focus-stealing Win32 GDI floating HUD (`WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED`) showing live recording duration, RMS level meter, transcription status, and completion preview.
- Embedded the custom photorealistic tuxedo-rabbit repository logo (`assets/logo-ui.jpg`) at the bottom of the left sidebar and as the `64×64` window/taskbar icon (using `image` crate with the `jpeg` feature), plus a multi-size Windows executable icon (`assets/app.ico` + `assets/app.rc` compiled via `rc.exe` in `build.rs`, `16`–`256 px`).

### Technical Vocabulary & Post-Processing
- Added dynamic **`prompt`** injection for `Qwen3-ASR` models and direct decoder **`keywords` / `keywords_alpha` / `keywords_guard`** score boosting for `Haas-ASR JA v1.0`.
- Added a built-in prompt-echo guard, hallucination blocklist, longest-first literal replacements, and ASCII-boundary regex rules compatible with adjacent Japanese text.
- Added `mtime`-based automatic hot-reload for `vocab.json`, an in-app GUI vocabulary editor with live conversion preview, and optional repository directory scanning (`auto_scan_dirs` in `config.json`).

### CLI Diagnostics & Documentation
- Added `devices` CLI inspection and a 9-check `--self-test` verification suite covering Win32 `INPUT` layout, CUDA FlashAttention runtime, vocabulary & echo guard, clipboard roundtrip, `winmm.dll` capture & silence trimming, `WH_KEYBOARD_LL` hooks (`lctrl` PTT + `rctrl` Toggle), floating HUD lifecycle, Silero VAD v6.2, and live ASR inference (`qwen3-asr-1.7b:q8_0` + `haas-ja-v1.0:q8_0`).
- Published under the [MIT License](LICENSE) with third-party notices in [licenses/THIRD-PARTY-NOTICES.md](licenses/THIRD-PARTY-NOTICES.md).
- Added bilingual EN/JA READMEs (`README.md`, `ja/README.md`) with UI screenshot, panel-by-panel overview, system requirements, and changelogs (`CHANGELOG.md`, `ja/CHANGELOG.md`).
