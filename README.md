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

<p align="center"><a href="CHANGELOG.md"><b>Changelog (v1.0.4)</b></a> · <a href="#system-requirements">System Requirements</a> · <a href="#quick-start-from-zero">Quick Start</a></p>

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

Starting from a clean Windows 10/11 PC, the sections below separate **what is already bundled**, **what you must install**, and **which mode fits your PC**.

### Already Included (No Setup Needed)

| Item | Included |
|---|---|
| `code-voice-input.exe` & `code-voice-input-mcp.exe` | Yes (prebuilt binaries at the repository root) |
| `speech.cpp v0.19.0` runtimes (`runtime/speech-cuda/`, `runtime/speech/`) | Yes (`~112.2 MB`; CUDA, Vulkan, and CPU DLLs) |
| Japanese UI fonts (`Zen Maru Gothic`) & app assets | Yes |
| **Python** | **Not required** (100% native Rust) |
| **Rust / Visual Studio Build Tools** | **Not required** unless building from source |

### Required on All PCs (Mandatory Minimum)

| Component | Requirement / How to Prepare |
|---|---|
| **OS** | Windows 10 or 11 (64-bit, `x86_64`) |
| **Microsoft Visual C++ Redistributable (x64)** | **Required** (`VCRUNTIME140.dll`, imported by both `code-voice-input.exe` and `code-voice-input-mcp.exe`). Install the **2015–2022 (x64)** package from [Microsoft Learn](https://learn.microsoft.com/en-us/cpp/windows/latest-supported-vc-redist) if missing. |
| **Display Driver (OpenGL)** | Any standard OpenGL-capable graphics driver (`OPENGL32.dll`, used by the `eframe` GUI) |
| **Microphone** | Any working Windows audio input device (`winmm.dll`, captured at 16 kHz mono PCM) |
| **System RAM** | 8 GB minimum (16 GB+ recommended) |
| **Storage** | **~143 MB** for repository files (exes + bundled runtimes + assets + source; `git clone` also includes `.git` history) + **~0.66–2.29 GB per downloaded GGUF model** in `models/` |
| **Internet** | Required **only once** to download models (`speech.exe pull` via the GUI); fully offline during normal use |
| **Administrator Privileges (UAC)** | `code-voice-input.exe` embeds a `requireAdministrator` manifest (and `start_gui.vbs` elevates via `runas`). Approve the UAC prompt on launch so global hotkeys and `Ctrl+V` auto-paste work across both standard and Administrator apps (UIPI). |

### Choose Your Execution Mode (GPU / CPU)

You only need **one** of the following paths:

| Mode | Hardware | Extra Software Needed | VRAM Needed | Recommended Model |
|---|---|---|---|---|
| **CUDA FlashAttention** *(fastest)* | **NVIDIA RTX 50 series (Blackwell)** — bundled `ggml-cuda.dll` targets `sm_120a` | 1. CUDA 13-capable NVIDIA driver<br>2. **[CUDA Toolkit 13.x](https://developer.nvidia.com/cuda-downloads)** (`cublas64_13.dll`, `cublasLt64_13.dll`, `cudart64_13.dll` auto-discovered via `CUDA_PATH` or `%ProgramFiles%\NVIDIA GPU Computing Toolkit\CUDA\v*\bin\x64`) | **~3 GB+ free** (`qwen3-asr-1.7b:q8_0`) or **~1.5 GB+ free** (`qwen3-asr-0.6b:q8_0`) | `qwen3-asr-1.7b:q8_0` |
| **Vulkan GPU** *(automatic fallback)* | **RTX 20/30/40**, AMD, or Intel GPU | Vulkan-capable GPU driver (`vulkan-1.dll`). **No CUDA Toolkit needed.** *(RTX 20/30/40 fall back here unless `speech.cpp` is rebuilt for that SM architecture.)* | Depends on model | `qwen3-asr-0.6b:q8_0` or `haas-ja-v1.0:q8_0` |
| **CPU-only** *(no GPU required)* | Any `x86_64` CPU (auto-dispatches SSE4.2 / AVX2 / AVX-512 via bundled `ggml-cpu-*.dll`) | None beyond the mandatory requirements above | **0 MB VRAM** | `haas-ja-v1.0:q8_0` + `Silero VAD v6.2` |

### Optional (Only When Building from Source)

| Component | Requirement |
|---|---|
| **Rust** | Stable toolchain (`x86_64-pc-windows-msvc`) via [rustup.rs](https://rustup.rs/) |
| **Visual Studio Build Tools** | C++ build tools workload (MSVC linker + Windows SDK `rc.exe` for embedding the manifest and `.exe` icon) |

---

## Supported Models

Model files are **not** included in the repository (`models/` is excluded from Git). Download and switch models from the **モデル・GPU (Model & GPU)** tab (fetched with SHA-256 verification via `speech.exe pull`).

| Model ID | Size | Runtime | Hint Mechanism | Notes |
|---|---|---|---|---|
| `qwen3-asr-1.7b:q8_0` | 2.18 GB | CUDA0 FlashAttention / Vulkan / CPU | `prompt` | Default; best bilingual (JA/EN) accuracy for code & technical terms |
| `qwen3-asr-0.6b:q8_0` | 0.84 GB | CUDA0 FlashAttention / Vulkan / CPU | `prompt` | Fast lightweight bilingual model |
| `haas-ja-v1.0:q8_0` | 0.66 GB | CPU (0 MB VRAM, ~53 ms) | `keywords` + `keywords_alpha` + `keywords_guard` | Japanese-focused direct keyword score boosting |
| `reazonspeech-v2:q8_0` | 0.66 GB | CUDA0 / Vulkan / CPU | — | Japanese FastConformer |
| `cohere-transcribe-2.0:q8_0` | 2.29 GB | CUDA0 / Vulkan / CPU | — | Multilingual batch recognition |

### Optional Silero VAD v6.2 (Recommended)

Place `silero-vad-309K-v6.2-F32.gguf` anywhere under `models/` (or fetch it once with `speech.exe`):

```powershell
$env:SPEECH_MODEL_DIR = ".\models"
$env:SPEECH_NO_UPDATE_CHECK = "1"
.\runtime\speech\speech.exe pull silero-vad
```

When present, Silero VAD v6.2 loads automatically on CPU (**0 MB VRAM**). Without it, the app falls back to built-in RMS silence trimming.

---

## Quick Start (From Zero)

Follow these steps in order on a fresh Windows 10/11 PC:

1. **Install Microsoft Visual C++ Redistributable (x64)**
   - Download and install the 2015–2022 **x64** package from [Microsoft Learn](https://learn.microsoft.com/en-us/cpp/windows/latest-supported-vc-redist). *(Skip if already installed.)*
2. **(RTX 50 series CUDA mode only) Install NVIDIA Driver + CUDA Toolkit 13.x**
   - Install a CUDA 13-capable NVIDIA driver and [CUDA Toolkit 13.x](https://developer.nvidia.com/cuda-downloads).
   - `cudart64_13.dll`, `cublas64_13.dll`, and `cublasLt64_13.dll` are not redistributed in this repository; the app locates them automatically via `CUDA_PATH` or `%ProgramFiles%\NVIDIA GPU Computing Toolkit\CUDA\v*\bin\x64`.
   - *(On RTX 20/30/40, AMD, Intel, or CPU-only PCs, skip this step — the app uses Vulkan/CPU automatically.)*
3. **Download or clone this repository**
   - Releases do not attach a separate binary ZIP. If Git is not installed, click **Code → Download ZIP** on GitHub and extract it to a writable folder (e.g., `C:\Tools\CodeVoiceInput-Rust`). Otherwise run `git clone https://github.com/ussoewwin/CodeVoiceInput-Rust.git`. Prebuilt `code-voice-input.exe`, `code-voice-input-mcp.exe`, and `runtime/` are already included.
4. **Launch the app**
   - Double-click **`code-voice-input.exe`** directly (it embeds a `requireAdministrator` manifest) and approve the Windows UAC prompt.
   - *(Optional)* `start_gui.vbs` is also provided as a fallback launcher, though VBScript is deprecated / an optional feature on Windows 11 24H2+.
   - On first launch of an unsigned executable, Windows **SmartScreen** ("More info" → "Run anyway") and security-software microphone access prompts may appear.
   - Check the sidebar status badge to confirm which backend started (`CUDA0 · FlashAttention` or `Vulkan/CPU`).
5. **Download a speech model (first run only)**
   - The app launches in the unloaded state (`未ロード`) until a model is downloaded, with **`qwen3-asr-1.7b:q8_0`** selected by default.
   - Open the **モデル・GPU (Model & GPU)** tab and download **`Qwen3-ASR 1.7B (Q8_0)`** (recommended for CUDA), or switch to and download **`Haas-ASR JA v1.0 (Q8_0)`** on CPU-only PCs (**0 MB VRAM**).
   - *(Optional)* Pull **Silero VAD v6.2** using the command above so silence/key clicks are filtered automatically.
6. **Start dictating into any app**
   - Click any text input box (editor, terminal, chat window, browser).
   - **Hold `Left Ctrl` briefly (~0.22 s)** to start recording (the floating HUD appears; release the key and speak normally).
   - **Tap `Left Ctrl` once** to stop recording, transcribe, and auto-paste directly into the focused input box.

> **Left-handed layout**: Check **左利き** in the top-right of the **Shortcut & Input Mode** card to switch the start/stop control key to `Right Ctrl` with identical combo-safe hold/tap behavior.

### Quick Troubleshooting

| Symptom | Check / Fix |
|---|---|
| Error saying `VCRUNTIME140.dll` is missing | Install **Microsoft Visual C++ 2015–2022 Redistributable (x64)**. |
| Sidebar shows `Vulkan/CPU` instead of `CUDA0` on an RTX 50 GPU | Confirm **CUDA Toolkit 13.x** is installed and run `.\code-voice-input.exe devices` to inspect detected DLLs and devices. |
| Model tab fails to download | Ensure internet access and write permission to the `models/` folder (no antivirus/firewall block on `speech.exe`). |
| `RMS` stays `0.0000` / nothing is recorded | Open **Windows Settings → Privacy & security → Microphone**, enable **Let desktop apps access your microphone**, and verify the active mic device. |
| Voice input does not paste into an app | Confirm the app started elevated (UAC approved) and check the target window name (`入力先`) shown above the waveform bar. |

---

## Configuration & Vocabulary

`config.json` and `vocab.json` are generated automatically on first launch and excluded from Git:

- **`config.json`**: Hotkey (`lctrl`, `rctrl`, `ctrl+shift+space`, `alt+space`, `f9`), `left_handed` (`true` maps the control key to `Right Ctrl`, `false` to `Left Ctrl`), input mode (`toggle` / `push_to_talk`), floating HUD toggle, Silero VAD threshold, `keywords_alpha` / `keywords_guard`, clipboard restore delay, idle VRAM auto-unload, and `auto_scan_dirs` (e.g. `["D:\\path\\to\\repos"]` to auto-populate project names as hints).
- **`vocab.json`**: Custom `initial_prompt_terms`, `extra_hotwords`, literal `replacements`, ASCII-boundary `regex_replacements`, and `hallucination_blocklist`. Changes reload automatically on the next transcription without restarting the app.
- **`history.log`**: UTF-8 recognition and timing log (excluded from Git).

---

## Build from Source

Requirements: Windows 10/11 x64, Rust (`x86_64-pc-windows-msvc`), and **Visual Studio Build Tools** (C++ workload / MSVC linker + Windows SDK `rc.exe`, required by `build.rs`).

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
      "command": "C:\\Tools\\CodeVoiceInput-Rust\\code-voice-input-mcp.exe",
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

See [CHANGELOG.md](CHANGELOG.md) for the release history (latest: **v1.0.4**).

---

## License

Released under the [MIT License](LICENSE). See [licenses/THIRD-PARTY-NOTICES.md](licenses/THIRD-PARTY-NOTICES.md) for third-party software, font, and model license notices.
