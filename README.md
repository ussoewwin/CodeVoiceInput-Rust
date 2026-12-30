# CodeVoiceInput-Rust

<table align="center">
  <tr>
    <td align="center" bgcolor="#3478ca" width="88" height="36"><font color="#ffffff"><b>EN</b></font></td>
    <td align="center" bgcolor="#e5e7eb" width="88" height="36"><a href="ja/README.md"><font color="#4b5563"><b>日本語</b></font></a></td>
  </tr>
</table>

A 100% native **Rust** (`eframe`/`egui`) Windows desktop voice input tool built for programming, technical writing, and local AI development workflows. No Python runtime required.

Powered by **speech.cpp v0.19.0** (`speech.dll` C ABI) with a bundled **CUDA FlashAttention runtime** (`runtime/speech-cuda/`, `GGML_CUDA_FA=ON`, `BF16` / `MMQ-Q8`, automatic Vulkan/CPU fallback), **Silero VAD v6.2** on CPU (0 MB VRAM), OS-level hotkey hooks (`WH_KEYBOARD_LL`), and a hot-reloading custom technical vocabulary.

---

## Features

- **Zero Python, Single Native App**: Runs completely in Rust with bundled `speech.cpp` Vulkan/CPU and CUDA runtimes (`runtime/speech/`, `runtime/speech-cuda/`) and `Zen Maru Gothic` Japanese fonts.
- **CUDA FlashAttention Acceleration**: Automatically selects `runtime/speech-cuda/` (`CUDA0`, `GGML_CUDA_CUBLAS_COMPUTE_TYPE=bf16`, `GGML_CUDA_MMQ_PREC=q8`) when NVIDIA CUDA 13 runtime DLLs are available; falls back to `runtime/speech/` (Vulkan/CPU) otherwise.
- **Combo-Safe `Left Ctrl` Hands-Free Toggle**:
  - Hold `Left Ctrl` alone for ~0.22 s to start recording (release immediately and speak hands-free), then tap `Left Ctrl` once to stop, transcribe, and auto-paste.
  - Standard shortcuts (`Ctrl+C`, `Ctrl+V`, `Ctrl+Z`, `Ctrl+A`, `Ctrl+S`) pass through natively without triggering or swallowing input.
  - Also supports `Right Ctrl` hijack, `Alt+Space` hijack, `Ctrl+Shift+Space`, `F9`, and Push-to-Talk mode.
- **Direct Auto-Paste Into Any App**:
  - Tracks the last external foreground window (`target_hwnd`) and restores focus before sending stepped `SendInput` `Ctrl+V` with hardware scan codes (`MapVirtualKeyW`), ensuring reliable input into Electron / Chromium / WebView2 chat boxes and native editors.
  - Preserves and restores clipboard text after paste (configurable delay, default `450 ms`).
- **Always-On-Top Floating HUD**: Lightweight Win32 GDI rounded overlay (`WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_LAYERED`) shows live recording duration, RMS level meter, GPU transcription state, and completion preview without ever stealing keyboard focus.
- **Neural Silero VAD v6.2 (CPU, 0 MB VRAM)**: Detects active speech segments via `speech_detect` before ASR inference to filter out silence, keyboard clicks, and ambient noise.
- **Technical Vocabulary & Deterministic Post-Processing**:
  - Dynamic `prompt` injection for LLM-based ASR (`Qwen3-ASR 1.7B` / `0.6B`) and direct decoder score boosting (`keywords` / `keywords_alpha` / `keywords_guard`) for `Haas-ASR JA v1.0`.
  - Built-in prompt-echo guard, hallucination blocklist, longest-first literal replacements, and ASCII-boundary regex rules compatible with adjacent Japanese text.
  - Live GUI editor with preview box, automatic `mtime` hot-reload for `vocab.json`, and optional repository directory scanning (`auto_scan_dirs` in `config.json`).
- **GPU Coexistence (ComfyUI / Local AI)**: One-click **VRAM Release** button and configurable idle auto-unload timer.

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

> **CUDA 13 runtime DLLs**: `cudart64_13.dll`, `cublas64_13.dll`, and `cublasLt64_13.dll` are not redistributed in this repository. On NVIDIA GPUs they are automatically discovered via `CUDA_PATH` or `%ProgramFiles%\NVIDIA GPU Computing Toolkit\CUDA\v*\bin\x64`.

---

## Configuration & Vocabulary

`config.json` and `vocab.json` are generated automatically on first launch and excluded from Git:

- **`config.json`**: Hotkey (`lctrl`, `rctrl`, `ctrl+shift+space`, `alt+space`, `f9`), input mode (`toggle` / `push_to_talk`), floating HUD toggle, Silero VAD threshold, `keywords_alpha` / `keywords_guard`, clipboard restore delay, idle VRAM auto-unload, and `auto_scan_dirs` (e.g. `["D:\\path\\to\\repos"]` to auto-populate project names as hints).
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
```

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
| `src/main.rs` | Entrypoint, single-instance mutex, `devices` CLI, and 9-check `--self-test` |
| `src/ui.rs` | Native `eframe`/`egui` 4-tab GUI, background worker thread, auto-paste & VRAM management |
| `src/speech_asr.rs` | `speech.dll` C ABI binding, CUDA FlashAttention / CPU / Vulkan routing, Silero VAD v6.2, model downloader |
| `src/audio_in.rs` | Native `winmm.dll` 16 kHz mono PCM capture (`CALLBACK_EVENT`), live RMS/waveform, silence trimming |
| `src/win32_io.rs` | Pure Win32 FFI: `WH_KEYBOARD_LL` hook (combo-safe `Left Ctrl`), target focus tracking, stepped `SendInput` `Ctrl+V`, UTF-16 clipboard |
| `src/hud.rs` | Always-on-top, non-focus-stealing Win32 GDI floating status pill |
| `src/vocab.rs` | Hot-reloading vocabulary manager, directory scanner, literal/regex post-processing, prompt-echo guard |
| `src/config.rs` | JSON configuration schema with forward-compatible defaults |

---

## License

Released under the [MIT License](LICENSE). See [licenses/THIRD-PARTY-NOTICES.md](licenses/THIRD-PARTY-NOTICES.md) for third-party software, font, and model license notices.
