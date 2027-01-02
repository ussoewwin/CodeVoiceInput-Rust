# 変更履歴 (Changelog)

<table align="center">
  <tr>
    <td align="center" bgcolor="#e5e7eb" width="88" height="36"><a href="../CHANGELOG.md"><font color="#4b5563"><b>EN</b></font></a></td>
    <td align="center" bgcolor="#3478ca" width="88" height="36"><font color="#ffffff"><b>日本語</b></font></td>
  </tr>
</table>

<p align="center"><a href="README.md">← README に戻る</a></p>

**CodeVoiceInput-Rust** の主な変更点をこのファイルに記録しています。

---

## [v1.0.4](releases/v1.0.4.md) — 2027-01-02

### 汎用読み上げ小数・複合漢数字正規化 & ゼロからの導入ガイド整備
- `src/vocab.rs` に `parse_spoken_fraction()` を追加し、`normalize_spoken_versions()` を任意桁の読み上げ小数（`零点九五 → 0.95`、`零点零零一二五 → 0.00125`、`ゼロ点八七五 → 0.875`、`ゼロ点ゼロファイブ → 0.05`、`一点二五 → 1.25`、`三点一四一五九 → 3.14159`）へ拡張（`零点を取った`、`一点だけ確認します`、`一点二だけ確認` は誤変換なし）。
- `src/vocab.rs` に `normalize_kanji_numbers()` を追加し、`百` / `千` / `万` を含む位取り漢数字（`9999万9999` まで：`三百二十五 → 325`、`千二百三十四 → 1234`、`四千九十六 → 4096`、`一万二千三百四十五 → 12345`、`一千万 → 10000000`）を正規化。熟語ガード（`八百屋`, `八百長`, `百科`, `百均`, `千葉`, `万死`, `千万`, `何百`, `数千`）・単体 `百`/`千` の文脈ガード・`postprocess_with_trace()` の `kanji_number` トレースを内蔵。
- `postprocess_with_trace()` の実行順を変更し、数値正規化をリテラル置換／正規表現より先に実行（既存の短い数値リテラルによる途中分断を防止）。`has_version_prefix()` に `クーダ` / `パイトーチ` / `パイソン` / `トーチ` を追加。
- `src/vocab.rs` に単体テスト 2 件（ライブラリ単体テスト計 9 件）、`code-voice-input-mcp.exe --self-test` に `test_vocab` 検証 2 件を追加。
- 日英 README（`README.md` / `ja/README.md`）の動作環境・クイックスタートをゼロの Windows 環境向けに全面整理。同梱済み項目、全環境必須項目（Windows 10/11 x64、Visual C++ 2015–2022 再頒布可能パッケージ x64 `VCRUNTIME140.dll`、OpenGL、マイク、RAM、追跡ファイル約 `143 MB`＋モデル容量、UAC 昇格）、3 実行モード（RTX 50 CUDA 13：`cublas64_13.dll` / `cublasLt64_13.dll` / `cudart64_13.dll`、Vulkan フォールバック、CPU 専用 VRAM 0 MB）、ビルド時要件（Visual Studio Build Tools + Windows SDK `rc.exe`）を明確化。
- `Code → Download ZIP` / `git clone` 手順、`code-voice-input.exe` 直接起動（SmartScreen / VBScript 補足）、初回「未ロード」状態と CPU 専用時の `Haas-ASR JA v1.0` 選択、全環境共通の `.\runtime\speech\speech.exe pull silero-vad`、Windows マイクプライバシー設定を含むトラブルシューティング表、および `mcp_config.json` 例パス（`C:\Tools\CodeVoiceInput-Rust`）を整備。

---

## [v1.0.3](releases/v1.0.3.md) — 2026-12-30

### タスクトレイ収納・単一パス辞書置換・MCP 拡張（18 ツール）
- 純 Win32 通知領域 **タスクトレイ**（`src/tray.rs`、`Shell_NotifyIconW`、追加クレート依存ゼロ）を実装。`minimize_to_tray`（`config.json`・GUI 切替、既定 `true`）により最小化時に `SW_HIDE` でトレイへ収納し、左クリック復元・右クリックメニュー（表示 / 録音切替 / VRAM 解放 / 終了）・`TaskbarCreated` 再登録に対応。
- `src/win32_io.rs` に `find_self_main_hwnd()` / `post_close_window()` を追加し、トレイ収納・復元・終了制御を整備。
- `src/vocab.rs` に `DEFAULT_PROMPT_TERM_LIMIT = 35` と `active_prompt_terms()` / `truncated_prompt_terms()` を追加。`edit_vocab` の `add_prompt_terms` を既定で先頭優先配置（`promote_to_front: true`）し、`get_vocab` / `edit_vocab` で `prompt_term_limit`・`active_prompt_terms_used`・`prompt_terms_truncated`・`prompt_truncation_warning` を返却。
- `src/vocab.rs` の逐次 `text.replace` を文字数降順の単一パス最長一致 `Regex`（上限超過時は手動最長一致スキャナーへフォールバック）へ置換し、ルール間の連鎖誤変換（例: `ダウンローダー` が `ダウンLoader` に崩れる問題）を根絶。
- MCP `update_config` に `auto_scan_enabled` / `auto_scan_dirs` を追加し、`IpcUpdateConfig` の `minimize_to_tray` 同期漏れを修正。さらに **`rescan_dirs`** IPC op および MCP ツールを追加（旧 GUI 起動中はスタンドアロンスキャンへ自動フォールバック）。
- `VocabTraceStep` / `VocabManager::postprocess_with_trace()` を追加し、`test_vocab` の返却に **`matched_rules`** トレース（`blocklist` / `prompt_echo` / `literal_guard` / `literal` / `regex` / `spoken_version`）を出力。
- `src/ui.rs` の `history.log` 記録を拡張し、辞書後処理で結果が変化した行に ` | RAW: <raw>` を併記。
- `VocabManager::save()` 前の 1 世代 **`vocab.prev.json`** バックアップ（`.gitignore` に `/vocab.prev.json` 追加）および **`restore_vocab_backup`** MCP ツール（現行ファイルとの可逆スワップ＋IPC 強制リロード）を追加し、MCP ツールを合計 **18 種**へ拡張。
- `src/vocab.rs` に単体テスト 4 件、`src/tray.rs` に `notify_icon_data_x64_size` を追加し、`code-voice-input-mcp.exe --self-test` を 18 ツール・`auto_scan_*` スキーマ・`matched_rules`・`prompt_term_limit`・`rescan_dirs` 対応へ拡張。

---

## [v1.0.2](releases/v1.0.2.md) — 2026-12-30

### MCP 使い勝手向上・読み上げバージョン正規化
- `edit_vocab` を強化し、配列 **`add_regex_rules`** による一括登録（既存の `add_regex_rule` も互換維持）、保存前の `RegexBuilder` 構文検証、`(pattern, flags)` 重複統合（upsert）、および削除／hotwords／ブロックリスト編集（`remove_regex_patterns` / `remove_prompt_terms` / `add_extra_hotwords` / `remove_extra_hotwords` / `add_blocklist` / `remove_blocklist`）に対応。
- `VocabManager::force_reload()` を追加し、IPC の `IpcReloadVocab` を無条件再読込へ変更（NTFS の粗粒 `mtime` による連続更新時の取りこぼしを防止）。
- `get_vocab` に `query` 部分一致絞り込み・`totals` 総件数メタデータを追加し、`get_history` に `only_transcriptions` / `query` フィルタを追加。
- `list_models` に稼働中 GUI からの `gui_running` / `loaded` / `active_device` を統合し、`get_status` に現在のキー／動作設定（`hotkey` / `left_handed` / `input_mode` / `vad_enabled` / `auto_paste` / `show_hud` / `auto_stop_silence_ms` / `selected_model_id`）を追加。
- 汎用 `vocab::normalize_spoken_versions()` を実装し、日本語読み上げバージョン・PEP 440 `.postN` 表記（例: `一点三点一ポストツー → 1.3.1.post2`、`二点十五点零ポストワン → 2.15.0.post1`、`CUDA十三点五 → CUDA13.5`）を自動正規化しつつ、`一点だけ確認します` 等の通常文の誤変換を防止。
- 読み上げバージョン正規化（UTF-8 文字境界安全確認含む）の単体テストを追加し、`code-voice-input-mcp.exe --self-test` を 11 項目へ拡張。

---

## [v1.0.1](releases/v1.0.1.md) — 2026-12-30

### MCP サーバー・認証付きローカル IPC
- 共通ロジックをライブラリクレート（`src/lib.rs`）へ整理し、2 バイナリ構成へ拡張（追加クレート依存ゼロ）：
  - `code-voice-input.exe`: 管理者権限 GUI（`requireAdministrator` マニフェストおよびマルチサイズ `.exe` アイコンを `cargo:rustc-link-arg-bin=code-voice-input=...` で限定適用）。
  - `code-voice-input-mcp.exe`: 通常権限で動作するネイティブ Rust 製 stdio **Model Context Protocol (MCP)** サーバー（`JSON-RPC 2.0`、`2024-11-05` / `2025-03-26`）。
- 認証付きローカルループバック NDJSON IPC（`src/ipc.rs`、`127.0.0.1:0`、非 HTTP・起動毎ランダムトークンを `.gitignore` 対象の `ipc.json` へ保存）を実装し、通常権限 MCP サーバーから管理者権限 GUI への安全な操作連携を実現。
- 16 個の MCP ツール（`get_status` / `list_models` / `load_model` / `unload_model` / `start_recording` / `stop_recording` / `cancel_recording` / `transcribe_wav` / `get_config` / `update_config` / `get_vocab` / `edit_vocab` / `test_vocab` / `get_history` / `paste_text` / `launch_gui`）を提供（GUI 未起動時も単体ツールは動作）。
- `transcribe_wav` 向けに純 Rust 製 RIFF/WAVE ローダー（`audio_in::load_wav_mono_16k`、16bit PCM / 32bit float・モノラル化・16 kHz リサンプル）を追加。
- IPC 経由の設定変更・辞書編集を GUI 表示と双方向同期（`cfg_sync_version` / `vocab_sync_version`）。
- `code-voice-input-mcp.exe --self-test` および IPC 往復／トークン認証の単体テストを追加。

---

## [v1.0.0](releases/v1.0.0.md) — 2026-12-30

プログラミング・技術文書・ローカル AI 開発向けに設計された、Python 依存ゼロ・100% ネイティブ Rust（`eframe`/`egui`）製 Windows 常駐音声入力ツール **CodeVoiceInput-Rust** の初回公開リリースです。

### 推論エンジン・ランタイム
- Python 不要の単一ネイティブ Rust アプリとして実装。
- **speech.cpp v0.19.0**（`speech.dll` C ABI）の 2 系統ランタイムを同梱：
  - **CUDA FlashAttention ランタイム**（`runtime/speech-cuda/`、`GGML_CUDA_FA=ON`、`BF16` / `MMQ-Q8`、`sm_120a` ターゲット）。システム上の CUDA 13 DLL（`cublas64_13.dll` / `cudart64_13.dll`）を自動検出。
  - **Vulkan / CPU フォールバックランタイム**（`runtime/speech/`、SSE4.2 / AVX2 / AVX-512 自動選択）。
- CPU 動作・VRAM 消費 `0 MB` の **Silero VAD v6.2**（`speech_detect`）を統合し、音声区間のみを推論へ渡す構成を実装（未配置時は内蔵 RMS 無音トリミングで動作）。
- `speech.exe pull`（SHA-256 検証付き）による 5 つの GGUF モデルに対応：`qwen3-asr-1.7b:q8_0`（既定）、`qwen3-asr-0.6b:q8_0`、`haas-ja-v1.0:q8_0`、`reazonspeech-v2:q8_0`、`cohere-transcribe-2.0:q8_0`。
- `haas-ja-v1.0:q8_0` を自動的に CPU ルーティング（VRAM `0 MB`・約 `53 ms` 推論）するよう最適化。

### グローバルホットキー・直接自動入力
- 純 Win32 `WH_KEYBOARD_LL` フックにより、**`Left Ctrl` / `Right Ctrl`** の両方でショートカット競合なしの **約 0.22 秒単独長押し開始 / 1 回押し停止（Toggle）** および Push-to-Talk モードを実装（`Ctrl+C` / `Ctrl+V` / `Ctrl+Z` / `Ctrl+A` / `Ctrl+S` 等はネイティブ動作）。
- 録音開始・終了のコントロールキーを `Left Ctrl` から `Right Ctrl` へ切り替える **「左利き」** チェックボックス（`config.json` の `left_handed`）を追加し、起動キーピル・UI ガイド・HUD 停止ヒントと自動同期。
- 代替ホットキー（`Alt+Space`、`Ctrl+Shift+Space`、`F9`）にも対応。
- 直前にフォーカスしていた外部ウィンドウ（`target_hwnd`）の自動記憶・フォーカス復帰、ハードウェアスキャンコード（`MapVirtualKeyW`）付きの段階的 `SendInput` `Ctrl+V`（Electron / Chromium / WebView2 対応）、UTF-16 クリップボード退避・復元（既定遅延 `450 ms`）を実装。
- Windows UAC の `requireAdministrator` マニフェスト（`assets/app.manifest` + `build.rs`、`start_gui.vbs` の `runas` 昇格）を内蔵し、標準で管理者権限起動する構成へ対応（通常権限・管理者権限の両アプリに対する UIPI 互換性を確保し、サイドバーのシステム状態カードにも権限状態を表示）。

### GUI・フローティング HUD・ロゴ
- 固定幅 `220 px` 左サイドバーとレイヤードダークスタジオテーマ（`eframe 0.38.1` / `egui`）、同梱日本語フォント `Zen Maru Gothic`（`Medium` / `Bold`）を備えた 4 タブ GUI を構築。左サイドバーに **「システム状態」** カードとワンクリック **「VRAM 解放」** ボタン、無操作時自動アンロードタイマーを配置。
- 48 本ミラー型のリアルタイム波形ビジュアライザー（モノスペース `RMS` 表示）、入力先ウィンドウ名表示、2 カラム構成のショートカット・動作オプションカード、`RAW:` 差分表示・再貼り付け／コピーボタン付きの結果パネルを実装。
- 最前面・非フォーカス奪取型の Win32 GDI フローティング HUD（`WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED`）により、録音経過時間・音量バー・変換状態・完了プレビューを表示。
- タキシード姿のリアルフォト・ウサギさんロゴ（`assets/logo-ui.jpg`）を左サイドバー下部および `64×64` ウィンドウ／タスクバーアイコンへ内蔵（`image` クレート `jpeg` feature 利用）し、Windows エクスプローラー表示用のマルチサイズ `.exe` アイコン（`assets/app.ico` + `assets/app.rc`、`build.rs` の `rc.exe` で埋め込み、`16`〜`256 px`）にも対応。

### 専門用語辞書・後処理
- `Qwen3-ASR` 系向けの **`prompt`** 文脈注入と、`Haas-ASR JA v1.0` 向けのデコーダ直接スコアブースト（**`keywords` / `keywords_alpha` / `keywords_guard`**）を実装。
- プロンプトエコー除去ガード、幻覚ブロックリスト、最長一致リテラル置換、日本語文字隣接でも機能する ASCII 境界正規表現を搭載。
- `vocab.json` の `mtime` 自動ホットリロード、変換プレビュー付き GUI 辞書エディタ、`config.json` の `auto_scan_dirs` によるリポジトリ名自動スキャンに対応。

### CLI 診断・ドキュメント
- `devices` サブコマンドおよび 9 項目 `--self-test`（Win32 `INPUT` サイズ、CUDA FlashAttention ランタイム、辞書・エコーガード、クリップボード往復、`winmm.dll` 録音・無音トリミング、`WH_KEYBOARD_LL` フック（`lctrl` PTT + `rctrl` Toggle）、HUD ライフサイクル、Silero VAD v6.2、`qwen3-asr-1.7b:q8_0` / `haas-ja-v1.0:q8_0` 実推論）を整備。
- [MIT License](../LICENSE) で公開し、サードパーティライセンス表記を [licenses/THIRD-PARTY-NOTICES.md](../licenses/THIRD-PARTY-NOTICES.md) に同梱。
- 日英 README（`README.md` / `ja/README.md`）、画面スクリーンショット解説、動作環境、および日英 Changelog（`CHANGELOG.md` / `ja/CHANGELOG.md`）を整備。
