<p align="center">
  <img src="assets/logo.jpeg" alt="CodeVoiceInput-Rust Logo" width="320">
</p>

<h1 align="center">CodeVoiceInput-Rust</h1>

<table align="center">
  <tr>
    <td align="center" bgcolor="#3478ca" width="88" height="36"><font color="#ffffff"><b>EN</b></font></td>
    <td align="center" bgcolor="#e5e7eb" width="88" height="36"><a href="ja/README.md"><font color="#4b5563"><b>日本語</b></font></a></td>
  </tr>
</table>

<p align="center"><a href="CHANGELOG.md"><b>Changelog (v1.0.3)</b></a> · <a href="#system-requirements">System Requirements</a> · <a href="#quick-start">Quick Start</a></p>

A 100% native **Rust** (`eframe`/`egui`) Windows desktop voice input tool built for programming, technical writing, and local AI development workflows. No Python runtime required.

Powered by **speech.cpp v0.19.0** (`speech.dll` C ABI) with a bundled **CUDA FlashAttention runtime** (`runtime/speech-cuda/`, `GGML_CUDA_FA=ON`, `BF16` / `MMQ-Q8`, automatic Vulkan/CPU fallback), **Silero VAD v6.2** on CPU (0 MB VRAM), OS-level hotkey hooks (`WH_KEYBOARD_LL`), and a hot-reloading custom technical vocabulary.

---

## Screenshot & UI Overview

<p align="center">
  <img src="assets/screenshot-main.png" alt="CodeVoiceInput-Rust Main GUI" width="900">
</p>

| Area | Panel | What It Shows & Controls |
|---|---|---|
| **Left Sidebar** | Navigation & System Status | Switches between **メイン (Main)**, **モデル・GPU (Model & GPU)**, **辞書・誤変換 (Vocabulary)**, and **履歴・ログ (History)**. The pinned bottom status card displays the active state badge (`待機中` / `録音中` / `変換中`), loaded model (`Qwen3-ASR 1.7B (Q8_0)`), backend (`CUDA0 · FlashAttention`), Silero VAD v6.2 state, and the one-click **VRAM 解放 (Release VRAM)** button. |
| **Top Right** | Voice Input Monitor | Shows the active hotkey gesture hint badge, the auto-detected target window title (`入力先`), a live **48-bar mirrored waveform visualizer** with monospace `RMS` readout, and the manual **録音開始 / 録音停止・入力** toggle button. |
| **Middle Left** | Shortcut & Input Mode | Selects the global hotkey (`Left Ctrl`, `Right Ctrl`, `Ctrl+Shift+Space`, `Alt+Space`, `F9`), places the **左利き (Left-handed)** checkbox at the top-right to switch the control key between `Left Ctrl` and `Right Ctrl`, and toggles input mode (**Toggle (ハンズフリー)** or **Push-to-Talk (長押し)**). |
| **Middle Right** | Behavior Options | Toggles floating HUD overlay, key swallowing, automatic `Ctrl+V` paste, clipboard restore, sound effects, Silero VAD v6.2, **最小化時にトレイ収納 (Minimize to Tray)**, and Toggle silence auto-stop timeout (`0 ms` = manual stop). |
| **Bottom** | Latest Recognition Result | Displays the transcribed and post-processed text (with `RAW:` diff when dictionary rules modified the output), timing/VAD/hint badges, and action buttons for **入力先へ再貼り付け (Ctrl+V)**, **コピー (Copy)**, and **フォルダを開く (Open Folder)**. |

---

## Features

- **Zero Python, Single Native App**: Runs completely in Rust with bundled `speech.cpp` Vulkan/CPU and CUDA runtimes (`runtime/speech/`, `runtime/speech-cuda/`) and `Zen Maru Gothic` Japanese fonts.
- **CUDA FlashAttention Acceleration**: Automatically selects `runtime/speech-cuda/` (`CUDA0`, `GGML_CUDA_CUBLAS_COMPUTE_TYPE=bf16`, `GGML_CUDA_MMQ_PREC=q8`) when NVIDIA CUDA 13 runtime DLLs are available; falls back to `runtime/speech/` (Vulkan/CPU) otherwise.
- **Combo-Safe `Left Ctrl` / `Right Ctrl` Hands-Free Toggle**:
  - Hold `Left Ctrl` alone for ~0.22 s to start recording (release immediately and speak hands-free), then tap `Left Ctrl` once to stop, transcribe, and auto-paste.
  - Enable the **左利き (Left-handed)** checkbox to switch the recording start/stop control key from `Left Ctrl` to `Right Ctrl` with identical combo-safe hold/tap behavior.
  - Standard shortcuts (`Ctrl+C`, `Ctrl+V`, `Ctrl+Z`, `Ctrl+A`, `Ctrl+S`) pass through natively without triggering or swallowing input.
  - Also supports `Alt+Space` hijack, `Ctrl+Shift+Space`, `F9`, and Push-to-Talk mode.
- **Direct Auto-Paste Into Any App**:
  - Tracks the last external foreground window (`target_hwnd`) and restores focus before sending stepped `SendInput` `Ctrl+V` with hardware scan codes (`MapVirtualKeyW`), ensuring reliable input into Electron / Chromium / WebView2 chat boxes and native editors.
  - Preserves and restores clipboard text after paste (configurable delay, default `450 ms`).
- **Always-On-Top Floating HUD & System Tray**: Lightweight Win32 GDI rounded overlay (`WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_LAYERED`) shows live recording duration, RMS level meter, GPU transcription state, and completion preview without ever stealing keyboard focus. Minimizing the window hides it cleanly to the bottom-right Windows system tray (with left-click restore and right-click menu: Show / Toggle Record / Release VRAM / Exit).
- **Neural Silero VAD v6.2 (CPU, 0 MB VRAM)**: Detects active speech segments via `speech_detect` before ASR inference to filter out silence, keyboard clicks, and ambient noise.
- **Technical Vocabulary & Deterministic Post-Processing**:
  - Dynamic `prompt` injection for LLM-based ASR (`Qwen3-ASR 1.7B` / `0.6B`) and direct decoder score boosting (`keywords` / `keywords_alpha` / `keywords_guard`) for `Haas-ASR JA v1.0`.
  - Built-in prompt-echo guard, hallucination blocklist, longest-first literal replacements, and ASCII-boundary regex rules compatible with adjacent Japanese text.
  - Live GUI editor with preview box, automatic `mtime` hot-reload for `vocab.json`, and optional repository directory scanning (`auto_scan_dirs` in `config.json`).
- **GPU Coexistence (ComfyUI / Local AI)**: One-click **VRAM 解放 (Release VRAM)** button in the sidebar status card and configurable idle auto-unload timer.

---

## System Requirements

| Component | Requirement / Notes |
|---|---|
| **OS** | Windows 10 / 11 (64-bit, `x86_64`) |
| **Python** | Not required (100% native Rust) |
| **Runtime Libraries** | Microsoft Visual C++ Redistributable (x64, `VCRUNTIME140.dll`) and an OpenGL-capable display driver (for the `eframe` GUI) |
| **Microphone** | Any Windows audio input device (`winmm.dll`, 16 kHz mono PCM) |
| **GPU — CUDA FlashAttention** (`runtime/speech-cuda/`) | NVIDIA Blackwell GPU (RTX 50 series; bundled `ggml-cuda.dll` targets `sm_120a`), CUDA 13-capable NVIDIA driver, and **CUDA Toolkit 13.x** (`cublas64_13.dll` / `cudart64_13.dll` auto-discovered via `CUDA_PATH` or `%ProgramFiles%\NVIDIA GPU Computing Toolkit\CUDA\v*\bin\x64`). Other NVIDIA architectures (e.g., RTX 20/30/40) automatically fall back to the bundled Vulkan/CPU runtime unless `speech.cpp` is rebuilt for that SM architecture. |
| **GPU / CPU Fallback** (`runtime/speech/`) | Any Vulkan-capable GPU (NVIDIA / AMD / Intel) or `x86_64` CPU (auto-dispatches SSE4.2 / AVX2 / AVX-512 via bundled `ggml-cpu-*.dll`). `haas-ja-v1.0:q8_0` and `Silero VAD v6.2` run natively on CPU with **0 MB VRAM**. |
| **VRAM** | ~3 GB+ free recommended for `qwen3-asr-1.7b:q8_0` (~1.5 GB+ for `qwen3-asr-0.6b:q8_0`); **0 MB VRAM** in CPU-only mode (`haas-ja-v1.0:q8_0` + Silero VAD) |
| **System RAM** | 8 GB minimum (16 GB+ recommended) |
| **Storage** | ~120 MB for the app and bundled runtimes + ~0.7–2.5 GB per downloaded GGUF model (`models/`) |
| **Network** | Only required for initial model downloads (`speech.exe pull`); fully offline during normal use |
| **Build from Source** *(optional)* | Rust (`x86_64-pc-windows-msvc`) + Visual Studio Build Tools (MSVC) |

> **Administrator Elevation (UIPI)**: `code-voice-input.exe` embeds a Windows UAC `requireAdministrator` manifest (and `start_gui.vbs` elevates via `runas`), so it launches with Administrator privileges automatically. This allows global hotkeys and `SendInput` (`Ctrl+V`) auto-paste to work reliably in both standard and elevated (Administrator) applications without extra setup.

---

## Supported Models

Download and switch models from the **Model & GPU** tab (fetched with SHA-256 verification via `speech.exe pull`). Model weights are stored in `models/` and excluded from Git.

| Model ID | Size | Runtime | Hint Mechanism | Notes |
|---|---|---|---|---|
| `qwen3-asr-1.7b:q8_0` | 2.18 GB | CUDA0 FlashAttention | `prompt` | Default; best bilingual (JA/EN) accuracy for code & technical terms |
| `qwen3-asr-0.6b:q8_0` | 0.84 GB | CUDA0 FlashAttention | `prompt` | Fast lightweight bilingual model |
| `haas-ja-v1.0:q8_0` | 0.66 GB | CPU (0 VRAM, ~53 ms) | `keywords` + `keywords_alpha` + `keywords_guard` | Japanese-focused direct keyword score boosting |
| `reazonspeech-v2:q8_0` | 0.66 GB | CUDA0 / CPU | — | Japanese FastConformer |
| `cohere-transcribe-2.0:q8_0` | 2.29 GB | CUDA0 | — | Multilingual batch recognition |

### Optional Silero VAD v6.2

Place `silero-vad-309K-v6.2-F32.gguf` anywhere under `models/` (or fetch it once with `speech.exe`):

```powershell
$env:SPEECH_MODEL_DIR = ".\models"
$env:SPEECH_NO_UPDATE_CHECK = "1"
.\runtime\speech-cuda\speech.exe pull silero-vad
```

When present, Silero VAD v6.2 loads automatically on CPU (0 MB VRAM). Without it, the app falls back to built-in RMS silence trimming.

---

## Quick Start

1. Clone or download this repository (a prebuilt `code-voice-input.exe` is included at the repository root).
2. Double-click `start_gui.vbs` (or `code-voice-input.exe`).
3. On first launch, open the **モデル・GPU (Model & GPU)** tab and download **`Qwen3-ASR 1.7B (Q8_0)`** (and optionally **`Haas-ASR JA v1.0 (Q8_0)`**).
4. Click any text input box (editor, terminal, chat window, browser).
5. **Hold `Left Ctrl` briefly (~0.22 s)** to start recording (the floating HUD appears; release the key and speak normally).
6. **Tap `Left Ctrl` once** to stop recording, transcribe, and auto-paste directly into the focused input box.

> **Left-handed layout**: Check **左利き** in the top-right of the **Shortcut & Input Mode** card to switch the start/stop control key to `Right Ctrl` with identical combo-safe hold/tap behavior.

> **CUDA 13 runtime DLLs**: `cudart64_13.dll`, `cublas64_13.dll`, and `cublasLt64_13.dll` are not redistributed in this repository. On NVIDIA GPUs they are automatically discovered via `CUDA_PATH` or `%ProgramFiles%\NVIDIA GPU Computing Toolkit\CUDA\v*\bin\x64`.

---

## Configuration & Vocabulary

`config.json` and `vocab.json` are generated automatically on first launch and excluded from Git:

- **`config.json`**: Hotkey (`lctrl`, `rctrl`, `ctrl+shift+space`, `alt+space`, `f9`), `left_handed` (`true` maps the control key to `Right Ctrl`, `false` to `Left Ctrl`), input mode (`toggle` / `push_to_talk`), floating HUD toggle, Silero VAD threshold, `keywords_alpha` / `keywords_guard`, clipboard restore delay, idle VRAM auto-unload, and `auto_scan_dirs` (e.g. `["D:\\path\\to\\repos"]` to auto-populate project names as hints).
- **`vocab.json`**: Custom `initial_prompt_terms`, `extra_hotwords`, literal `replacements`, ASCII-boundary `regex_replacements`, and `hallucination_blocklist`. Changes reload automatically on the next transcription without restarting the app.
- **`history.log`**: UTF-8 recognition and timing log (excluded from Git).

---

## Build from Source

Requirements: Windows 10/11 x64 and Rust (`x86_64-pc-windows-msvc`).

```powershell
git clone https://github.com/ussoewwin/CodeVoiceInput-Rust.git
cd CodeVoiceInput-Rust
cargo build --release
copy target\release\code-voice-input.exe .\code-voice-input.exe
copy target\release\code-voice-input-mcp.exe .\code-voice-input-mcp.exe
```

## MCP Server (Stdio Integration)

`code-voice-input-mcp.exe` is a standalone, non-elevated native Rust stdio **Model Context Protocol (MCP)** server (`JSON-RPC 2.0`, `2024-11-05` / `2025-03-26`).

- When the elevated GUI (`code-voice-input.exe`) is running, it bridges live recording, model switching, config updates, vocabulary reloads, and UIPI-safe pasting over an authenticated loopback NDJSON IPC socket (`127.0.0.1:0`, token stored in `ipc.json`).
- When the GUI is closed, standalone tools (`get_status`, `list_models`, `get_config`, `update_config`, `rescan_dirs`, `get_vocab`, `edit_vocab`, `restore_vocab_backup`, `test_vocab`, `get_history`, `transcribe_wav`, `launch_gui`) continue to work directly.

### Client Configuration (`mcp_config.json`)

```json
{
  "mcpServers": {
    "code_voice_input": {
      "command": "D:\\USERFILES\\CodeVoiceInput-Rust\\code-voice-input-mcp.exe",
      "args": [],
      "type": "stdio"
    }
  }
}
```

### Exposed Tools (18)

| Tool | Mode | Description |
|---|---|---|
| `get_status` | Live / Standalone | Active state, elevation, model, backend, VAD, active hotkey/options, target window, last result |
| `list_models` | Standalone / Live | Catalog models, local GGUF status, live `loaded` state & device, sizes, capabilities, Silero VAD presence |
| `load_model` | Live GUI | Load a downloaded ASR model into the running GUI |
| `unload_model` | Live GUI | Unload active model to release VRAM |
| `start_recording` | Live GUI | Start microphone capture |
| `stop_recording` | Live GUI | Stop capture and optionally wait for transcription & auto-paste result |
| `cancel_recording` | Live GUI | Cancel active capture without transcribing |
| `transcribe_wav` | Standalone | Transcribe a local WAV (16-bit PCM / 32-bit float) with CUDA/CPU + VAD + vocab |
| `get_config` | Standalone | Read `config.json` |
| `update_config` | Live / Standalone | Partially patch `config.json`, including `auto_scan_enabled` and `auto_scan_dirs` (syncs live GUI + `WH_KEYBOARD_LL` hook) |
| `rescan_dirs` | Live / Standalone | Reload `auto_scan_enabled` / `auto_scan_dirs` from `config.json` and rescan project directories into hotwords |
| `get_vocab` | Standalone | Read `vocab.json` with optional `query` substring filter, section `totals`, prompt-window usage (`prompt_term_limit`, `active_prompt_terms_used`, `prompt_terms_truncated`), and backup flag |
| `edit_vocab` | Live / Standalone | Batch add/remove prompt terms (promoted to the active top-35 prompt window by default), hotwords, replacements, validated/upserted `add_regex_rules`, and blocklist entries; writes a 1-generation `vocab.prev.json` backup before saving and force-reloads GUI |
| `restore_vocab_backup` | Live / Standalone | Restore `vocab.json` from `vocab.prev.json` (swapping the current file into the backup slot) and force-reload GUI |
| `test_vocab` | Standalone | Preview vocabulary post-processing (single-pass longest-match literals, regex rules, spoken version normalization) with a `matched_rules` trace |
| `get_history` | Standalone | Return recent lines from `history.log` (`only_transcriptions`, `query`, `limit`); lines altered by post-processing include `| RAW: ...` |
| `paste_text` | Live GUI | Paste text into last external window via elevated GUI |
| `launch_gui` | Standalone | Launch `code-voice-input.exe` with UAC elevation (`runas`) |

## CLI Diagnostics

```powershell
# Print detected speech.cpp backend, FlashAttention status, and GPU/CPU devices
.\code-voice-input.exe devices

# Run the 9-check automated self-test
.\code-voice-input.exe --self-test
```

---

## Architecture

| File | Responsibility |
|---|---|
| `src/lib.rs` | Shared library crate exporting core modules to both GUI and MCP binaries |
| `src/main.rs` | GUI entrypoint, single-instance mutex, `devices` CLI, and 9-check `--self-test` |
| `src/mcp_main.rs` | Non-elevated native Rust stdio MCP server (`code-voice-input-mcp.exe`, 18 tools) |
| `src/ipc.rs` | Authenticated loopback NDJSON IPC (`127.0.0.1:0`, `ipc.json`) |
| `src/ui.rs` | Native `eframe`/`egui` 4-tab GUI, background worker thread, auto-paste & VRAM management |
| `src/speech_asr.rs` | `speech.dll` C ABI binding, CUDA FlashAttention / CPU / Vulkan routing, Silero VAD v6.2, model downloader |
| `src/audio_in.rs` | Native `winmm.dll` 16 kHz mono PCM capture (`CALLBACK_EVENT`), live RMS/waveform, silence trimming |
| `src/win32_io.rs` | Pure Win32 FFI: `WH_KEYBOARD_LL` hook (combo-safe `Left Ctrl` / `Right Ctrl`), target focus tracking, stepped `SendInput` `Ctrl+V`, UTF-16 clipboard |
| `src/hud.rs` | Always-on-top, non-focus-stealing Win32 GDI floating status pill |
| `src/tray.rs` | Pure Win32 notification-area system tray icon (`Shell_NotifyIconW`) with minimize-to-tray & context menu |
| `src/vocab.rs` | Hot-reloading vocabulary manager, 1-generation backup/restore, directory scanner, single-pass literal/regex post-processing with trace, prompt-echo guard |
| `src/config.rs` | JSON configuration schema with forward-compatible defaults |

---

## Changelog

See [CHANGELOG.md](CHANGELOG.md) for the release history (latest: **v1.0.3**).

---

## License

Released under the [MIT License](LICENSE). See [licenses/THIRD-PARTY-NOTICES.md](licenses/THIRD-PARTY-NOTICES.md) for third-party software, font, and model license notices.
