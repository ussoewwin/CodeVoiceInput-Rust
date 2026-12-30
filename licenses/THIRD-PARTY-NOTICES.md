# Third-Party Notices

This repository redistributes or links against the following third-party software and assets:

- **speech.cpp v0.19.0** (`runtime/speech/`, `runtime/speech-cuda/`, built on `ggml`) — MIT License. See `LICENSE-speech.cpp-MIT.txt`.
- **Zen Maru Gothic** (`assets/fonts/ZenMaruGothic-Medium.ttf`, `assets/fonts/ZenMaruGothic-Bold.ttf`) — SIL Open Font License 1.1. See `ZenMaruGothic-OFL.txt`.
- **eframe / egui** — Dual-licensed under MIT or Apache-2.0.
- **libloading**, **serde**, **serde_json**, **regex** — MIT / Apache-2.0.

## Downloadable Models (Not Redistributed in This Repository)

Models fetched into `models/` at runtime remain under their respective upstream licenses:

- **Qwen3-ASR 1.7B / 0.6B** (`Qwen/Qwen3-ASR`, GGUF by `sakasegawa`) — Apache-2.0.
- **Haas-ASR JA v1.0** (`third-intelligence/Haas-ja-v1.0`, GGUF by `sakasegawa`) — Apache-2.0.
- **ReazonSpeech NeMo v2** (`reazon-research/reazonspeech-nemo-v2`, GGUF by `sakasegawa`) — Apache-2.0.
- **Cohere Transcribe 2.0** (GGUF via `speech.cpp` catalog) — see upstream license.
- **Silero VAD v6.2** (`snakers4/silero-vad`, GGUF by `sakasegawa`) — MIT License.
