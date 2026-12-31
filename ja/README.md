<p align="center">
  <img src="../assets/logo.jpeg" alt="CodeVoiceInput-Rust ロゴ" width="320">
</p>

<h1 align="center">CodeVoiceInput-Rust</h1>

<table align="center">
  <tr>
    <td align="center" bgcolor="#e5e7eb" width="88" height="36"><a href="../README.md"><font color="#4b5563"><b>EN</b></font></a></td>
    <td align="center" bgcolor="#3478ca" width="88" height="36"><font color="#ffffff"><b>日本語</b></font></td>
  </tr>
</table>

<p align="center"><a href="CHANGELOG.md"><b>変更履歴 / Changelog (v1.0.3)</b></a> · <a href="#動作環境">動作環境</a> · <a href="#クイックスタートゼロからの手順">クイックスタート</a></p>

Python 依存ゼロ・100% ネイティブ **Rust** (`eframe`/`egui`) で動作する、プログラミング・技術文書・ローカル AI 開発向けの Windows 常駐音声入力ツールです。

推論エンジンには **speech.cpp v0.19.0**（`speech.dll` C ABI）を採用し、**CUDA FlashAttention ランタイム**（`runtime/speech-cuda/`、`GGML_CUDA_FA=ON`、`BF16` / `MMQ-Q8`、Vulkan/CPU 自動フォールバック）、**Silero VAD v6.2**（CPU・VRAM 消費 0）、OS レベルのホットキーフック（`WH_KEYBOARD_LL`）、ホットリロード対応の技術用語辞書を備えています。

---

## スクリーンショット・画面解説

<p align="center">
  <img src="../assets/screenshot-main.png" alt="CodeVoiceInput-Rust メイン画面" width="900">
</p>

| 領域 | パネル | 内容・操作 |
|---|---|---|
| **左サイドバー** | ナビゲーション＆システム状態 | **メイン** / **モデル・GPU** / **辞書・誤変換** / **履歴・ログ** の 4 タブを切替。下部のシステム状態カードに、現在のステータス（`待機中` / `録音中` / `変換中`）、読込中モデル（`Qwen3-ASR 1.7B (Q8_0)`）、推論経路（`CUDA0 · FlashAttention`）、Silero VAD v6.2 稼働状態、およびワンクリックの **「VRAM 解放」** ボタンを常時表示します。 |
| **右上** | 音声入力モニター | 現在のホットキー操作ガイドバッジ、自動検出した **入力先ウィンドウ名**、48 本ミラー型の **リアルタイム波形ビジュアライザー**（右上にモノスペース `RMS` 値表示）、および手動の **「録音開始 / 録音停止・入力」** ボタンを配置しています。 |
| **中段・左** | ショートカット & 入力方式 | グローバルホットキー（`Left Ctrl` / `Right Ctrl` / `Ctrl+Shift+Space` / `Alt+Space` / `F9`）、右上に配置した **「左利き」** チェックボックス（`Left Ctrl` ↔ `Right Ctrl` 切替）、および入力方式（**Toggle（ハンズフリー）** / **Push-to-Talk（長押し）**）を設定できます。 |
| **中段・右** | 動作オプション | フローティング HUD 表示、他アプリへのキー横取り、自動貼り付け（`Ctrl+V`）、クリップボード復元、効果音、Silero VAD 有効、**最小化時にトレイ収納**、および Toggle 無音自動停止（`0 ms` = 手動停止）を設定できます。 |
| **下段** | 最新の認識結果 | 最新の変換結果（辞書置換が入った場合は `RAW:` 差分も併記）、音声長・推論時間・VAD 区間・ヒント使用バッジ、および **「入力先へ再貼り付け (Ctrl+V)」** / **「コピー」** / **「フォルダを開く」** ボタンを備えています。 |

---

## 主な特徴

- **完全ネイティブ Rust（Python 不要）**: `speech.cpp`（Vulkan/CPU・CUDA）ランタイムと日本語フォント `Zen Maru Gothic` を同梱し、単一アプリとして完結します。
- **CUDA FlashAttention 高速推論**: NVIDIA GPU + CUDA 13 ランタイム DLL 環境では `runtime/speech-cuda/`（`CUDA0`、`GGML_CUDA_CUBLAS_COMPUTE_TYPE=bf16`、`GGML_CUDA_MMQ_PREC=q8`）を自動選択。非 NVIDIA 環境では `runtime/speech/`（Vulkan/CPU）へ自動フォールバックします。
- **ショートカット競合なしの `Left Ctrl` / `Right Ctrl` ハンズフリー操作**:
  - **`Left Ctrl` を約 0.22 秒単独長押し**すると録音開始（すぐ手を離して普通に話せます）。
  - 話し終わったら **`Left Ctrl` を 1 回軽く押す**と録音停止・GPU 変換・自動貼り付け。
  - **「左利き」** チェックボックスを有効にすると、録音開始・終了のコントロールキーを `Left Ctrl` から `Right Ctrl` へ切り替えます（同じ長押し開始・1 回押し停止／ショートカット競合なし）。
  - `Ctrl+C` / `Ctrl+V` / `Ctrl+Z` / `Ctrl+A` / `Ctrl+S` などの同時押しショートカットはそのままネイティブ動作します。
  - `Alt+Space` 乗っ取り、`Ctrl+Shift+Space`、`F9`、および Push-to-Talk（ずっと長押し）にも切替可能です。
- **チャット欄・エディタへの直接自動入力**:
  - 直前にフォーカスしていた外部ウィンドウ（`target_hwnd`）を常時記憶し、GUI 側から停止・再貼り付けしても自動で元のウィンドウへフォーカスを戻します。
  - ハードウェアスキャンコード（`MapVirtualKeyW`）付きの段階的 `SendInput` `Ctrl+V` により、Electron / Chromium / WebView2 ベースのエディタやチャット欄にも確実に入力できます（クリップボード退避・復元遅延も既定 `450 ms` で調整可能）。
- **最前面・非フォーカス奪取型フローティング HUD & タスクトレイ収納**: Win32 GDI 製の軽量オーバーレイ（`WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_LAYERED`）で、入力フォーカスを奪わずに録音経過時間・音量バー・変換状態・完了プレビューを表示します。ウィンドウ最小化時は右下のタスクトレイに収納され、左クリックで再表示、右クリックで「ウィンドウを表示 / 録音開始・停止 / VRAM 解放 / 終了」を操作できます。
- **Silero VAD v6.2（CPU・VRAM 0）**: `speech_detect` で人の声の区間だけを抽出してから ASR へ渡すため、無音・打鍵音・環境ノイズによる誤変換を大幅に抑制します。
- **専門用語ヒント＆決定的置換辞書**:
  - `Qwen3-ASR` 系では `prompt` 文脈誘導、`Haas-ASR JA v1.0` では `keywords` / `keywords_alpha` / `keywords_guard` による直接スコアブーストに対応。
  - プロンプトエコー除去ガード、幻覚ブロックリスト、最長一致置換、日本語文字隣接でも機能する ASCII 境界正規表現を搭載。
  - GUI 上での追加・削除・テストプレビューに加え、`vocab.json` の自動ホットリロードと `config.json` の `auto_scan_dirs` によるリポジトリ名自動スキャンに対応。
- **ComfyUI 等との GPU 共存**: 左サイドバー下部の **「VRAM 解放」** ボタンおよび無操作時の自動アンロードタイマーで、いつでも GPU メモリを解放できます。

---

## 動作環境

何もない Windows 10/11 環境（ゼロの状態）から動かすために、**「すでに同梱されていて不要なもの」**・**「全員必須のもの」**・**「GPU/CPU ごとの構成」** を分けて整理しています。

### すでに同梱済み（個別インストール不要）

| 項目 | 状態 |
|---|---|
| `code-voice-input.exe` / `code-voice-input-mcp.exe` | 同梱済み（リポジトリ直下にビルド済み実行ファイルあり） |
| `speech.cpp v0.19.0` ランタイム（`runtime/speech-cuda/`・`runtime/speech/`） | 同梱済み（約 `112.2 MB`：CUDA / Vulkan / CPU DLL 一式） |
| 日本語 UI フォント（`Zen Maru Gothic`）・アセット | 同梱済み |
| **Python** | **不要**（100% ネイティブ Rust） |
| **Rust / Visual Studio Build Tools** | **通常利用では不要**（ソースから自分でビルドする場合のみ必要） |

### 全環境で必須（最低限必要なもの）

| 項目 | 要件・準備方法 |
|---|---|
| **OS** | Windows 10 / 11（64bit、`x86_64`） |
| **Microsoft Visual C++ 再頒布可能パッケージ（x64）** | **必須**（`VCRUNTIME140.dll`。GUI・MCP 両バイナリが利用）。未導入の場合は [Microsoft Learn](https://learn.microsoft.com/en-us/cpp/windows/latest-supported-vc-redist) から **2015–2022（x64）** をインストールしてください。 |
| **OpenGL 対応ディスプレイドライバ** | `eframe` GUI 描画用（`OPENGL32.dll`）。通常の Windows グラフィックドライバが入っていれば問題ありません。 |
| **マイク** | Windows で認識されている音声入力デバイス（`winmm.dll`、16 kHz モノラル PCM で録音） |
| **システム RAM** | 最低 8 GB（16 GB 以上推奨） |
| **ストレージ空き容量** | リポジトリの追跡ファイル全体（exe＋同梱ランタイム＋フォント・画像＋ソース）**約 143 MB**（`git clone` 時は `.git` 履歴分が加わります）＋ ダウンロードした GGUF モデル 1 本あたり **約 0.66〜2.29 GB**（`models/` に保存） |
| **インターネット接続** | 初回のモデルダウンロード（`speech.exe pull`）時のみ必要。通常利用時は完全オフライン動作 |
| **管理者権限（UAC）** | `code-voice-input.exe` には `requireAdministrator` マニフェストを埋め込み済み（`start_gui.vbs` も `runas` で昇格起動）。起動時の UAC 確認を許可すると、通常権限・管理者権限の両アプリに対してホットキー監視と `Ctrl+V` 自動入力が動作します（UIPI 対応）。 |

### 実行モード別の追加要件（どれか 1 つを選択）

| モード | 対象ハードウェア | 追加で必要なもの | VRAM 目安 | おすすめモデル |
|---|---|---|---|---|
| **CUDA FlashAttention**（最速・推奨） | **NVIDIA RTX 50 シリーズ（Blackwell）**<br>※同梱 `ggml-cuda.dll` は `sm_120a` ターゲット | 1. CUDA 13 対応 NVIDIA ドライバ<br>2. **[CUDA Toolkit 13.x](https://developer.nvidia.com/cuda-downloads)**（`cublas64_13.dll` / `cublasLt64_13.dll` / `cudart64_13.dll` を `CUDA_PATH` または `%ProgramFiles%\NVIDIA GPU Computing Toolkit\CUDA\v*\bin\x64` から自動検出） | `qwen3-asr-1.7b:q8_0`：**空き約 3 GB 以上**<br>`qwen3-asr-0.6b:q8_0`：**空き約 1.5 GB 以上** | `qwen3-asr-1.7b:q8_0` |
| **Vulkan GPU**（自動フォールバック） | **RTX 20/30/40**・AMD・Intel GPU | Vulkan 対応 GPU ドライバ（`vulkan-1.dll`）。**CUDA Toolkit は不要。**<br>※RTX 20/30/40 は `speech.cpp` を対象 SM で再ビルドしない限り自動的にこちらへ切り替わります。 | モデルに依存 | `qwen3-asr-0.6b:q8_0` / `haas-ja-v1.0:q8_0` |
| **CPU 専用**（GPU 不要） | 任意の `x86_64` CPU（同梱 `ggml-cpu-*.dll` で SSE4.2 / AVX2 / AVX-512 を自動選択） | 上記「全環境で必須」以外は **不要** | **VRAM 0 MB** | `haas-ja-v1.0:q8_0` ＋ `Silero VAD v6.2` |

### ソースからビルドする場合のみ（任意）

| 項目 | 要件 |
|---|---|
| **Rust** | `x86_64-pc-windows-msvc` 安定版（[rustup.rs](https://rustup.rs/)） |
| **Visual Studio Build Tools** | C++ によるデスクトップ開発ワークロード（MSVC リンカ＋マニフェスト／アイコン埋込用 Windows SDK `rc.exe`） |

---

## 対応モデル

モデル本体はリポジトリに含まれません（`models/` は Git 管理対象外）。GUI の **「モデル・GPU」** タブからワンクリックでダウンロード・切替できます（`speech.exe pull` による SHA-256 検証付き）。

| モデル ID | サイズ | 実行経路 | 語彙強化方式 | 特徴 |
|---|---|---|---|---|
| `qwen3-asr-1.7b:q8_0` | 2.18 GB | CUDA0 FlashAttention / Vulkan / CPU | `prompt` | 既定モデル。日英混じり・技術用語に最高精度 |
| `qwen3-asr-0.6b:q8_0` | 0.84 GB | CUDA0 FlashAttention / Vulkan / CPU | `prompt` | 軽量・高速な日英モデル |
| `haas-ja-v1.0:q8_0` | 0.66 GB | CPU（VRAM 0 MB・約 53 ms） | `keywords` + `keywords_alpha` + `keywords_guard` | 日本語特化・固有名詞の直接スコアブースト対応 |
| `reazonspeech-v2:q8_0` | 0.66 GB | CUDA0 / Vulkan / CPU | — | 日本語 FastConformer |
| `cohere-transcribe-2.0:q8_0` | 2.29 GB | CUDA0 / Vulkan / CPU | — | 多言語バッチ認識向け |

### Silero VAD v6.2（任意・推奨）

`silero-vad-309K-v6.2-F32.gguf` を `models/` 配下に配置すると、自動で CPU に常駐（**VRAM 0 MB**）して有効化されます。

```powershell
$env:SPEECH_MODEL_DIR = ".\models"
$env:SPEECH_NO_UPDATE_CHECK = "1"
.\runtime\speech\speech.exe pull silero-vad
```

未配置の場合は内蔵の RMS 無音トリミングで動作します。

---

## クイックスタート（ゼロからの手順）

クリーンな Windows 10/11 PC から動かす手順です。上から順に実行してください。

1. **Microsoft Visual C++ 再頒布可能パッケージ（x64）を入れる**
   - [Microsoft Learn](https://learn.microsoft.com/en-us/cpp/windows/latest-supported-vc-redist) から **2015–2022（x64）** をインストールします（すでに導入済みならスキップ）。
2. **（RTX 50 シリーズ CUDA 利用時のみ）NVIDIA ドライバ ＋ CUDA Toolkit 13.x を入れる**
   - CUDA 13 対応ドライバと [CUDA Toolkit 13.x](https://developer.nvidia.com/cuda-downloads) をインストールします。
   - `cudart64_13.dll`・`cublas64_13.dll`・`cublasLt64_13.dll` はリポジトリに含まれないため、アプリは `CUDA_PATH` または `%ProgramFiles%\NVIDIA GPU Computing Toolkit\CUDA\v*\bin\x64` から自動検出します。
   - ※RTX 20/30/40・AMD・Intel・CPU 専用環境ではこの手順は不要です（自動で Vulkan/CPU を使用します）。
3. **本リポジトリをクローン／ダウンロードする**
   - GitHub Releases には個別バイナリ ZIP を添付していません。Git が入っていない場合は GitHub ページの **Code → Download ZIP** から取得し、書き込み可能なフォルダ（例：`C:\Tools\CodeVoiceInput-Rust`）へ展開してください。Git がある場合は `git clone https://github.com/ussoewwin/CodeVoiceInput-Rust.git` で取得できます。ビルド済み `code-voice-input.exe`・`code-voice-input-mcp.exe`・`runtime/` は同梱済みです。
4. **アプリを起動する**
   - **`code-voice-input.exe`** を直接ダブルクリックし（`requireAdministrator` マニフェスト内蔵）、UAC の確認画面で「はい」を選びます。
   - （補足）`start_gui.vbs` も同梱していますが、Windows 11 24H2 以降では VBScript が非推奨／オプション機能化されているため、`.exe` の直接起動を標準としています。
   - 初回起動時は未署名実行ファイルに対する Windows **SmartScreen**（「詳細情報」→「実行」）や、セキュリティソフトのマイク許可確認が表示される場合があります。
   - 左サイドバー下部のステータス表示で、認識されたバックエンド（`CUDA0 · FlashAttention` または `Vulkan/CPU`）を確認できます。
5. **音声モデルをダウンロードする（初回のみ）**
   - 初回起動時はモデル未取得のため「未ロード」状態で、既定選択は **`qwen3-asr-1.7b:q8_0`** になっています。
   - **「モデル・GPU」** タブを開き、CUDA 環境なら **`Qwen3-ASR 1.7B (Q8_0)`** をダウンロードしてください。CPU 専用（**VRAM 0 MB**）で動かす場合は、**`Haas-ASR JA v1.0 (Q8_0)`** を選んでダウンロード・切替を行ってください。
   - （任意）上のコマンドで **Silero VAD v6.2** も入れておくと、無音や打鍵音が自動で除外されます。
6. **任意の入力欄で音声入力する**
   - 入力したいチャット欄やエディタをクリックしてカーソルを置きます。
   - **`Left Ctrl` を少し（約 0.22 秒）長押し**して録音開始（画面下に HUD が表示されたら手を離して OK）。
   - 話し終わったら **`Left Ctrl` を 1 回軽く押す**と、変換してカーソル位置へ自動入力されます。

> **左利き設定**: **「ショートカット & 入力方式」** カード右上の **「左利き」** チェックを有効にすると、録音開始・終了のコントロールキーが `Right Ctrl` に切り替わります（同じ長押し開始・1 回押し停止／ショートカット競合なし）。

### うまく動かない時の確認ポイント

| 症状 | 原因・対処 |
|---|---|
| `VCRUNTIME140.dll` が見つからないと表示される | **Microsoft Visual C++ 2015–2022 再頒布可能パッケージ（x64）** をインストールしてください。 |
| RTX 50 なのにサイドバーが `Vulkan/CPU` になる | **CUDA Toolkit 13.x** の導入を確認し、`.\code-voice-input.exe devices` で検出結果を確認してください。 |
| モデルがダウンロードできない | ネット接続、`models/` フォルダへの書込権限、セキュリティソフトによる `speech.exe` のブロック有無を確認してください。 |
| `RMS` が `0.0000` のまま録音されない | Windows の **「設定 → プライバシーとセキュリティ → マイク」** で **「デスクトップ アプリにマイクへのアクセスを許可する」** をオンにし、使用マイク設定を確認してください。 |
| 自動貼り付けが入らない | UAC 昇格付きで起動していること、および波形上部の **「入力先」** に対象ウィンドウ名が表示されていることを確認してください。 |

---

## 設定・辞書ファイル

`config.json` と `vocab.json` は初回起動時に自動生成されます（Git 管理対象外）。

- **`config.json`**: ホットキー（`lctrl` / `rctrl` / `ctrl+shift+space` / `alt+space` / `f9`）、`left_handed`（`true` で `Right Ctrl`、`false` で `Left Ctrl`）、入力方式（`toggle` / `push_to_talk`）、HUD 表示、Silero VAD しきい値、`keywords_alpha` / `keywords_guard`、クリップボード復元遅延、無操作時 VRAM 自動解放、`auto_scan_dirs`（リポジトリフォルダを列挙するとフォルダ名をヒントへ自動登録）。
- **`vocab.json`**: `initial_prompt_terms`、`extra_hotwords`、置換ルール `replacements`、正規表現 `regex_replacements`、幻覚除外 `hallucination_blocklist`。ファイル編集は次の変換から再起動なしで即反映されます。
- **`history.log`**: UTF-8 認識履歴・処理時間ログ（Git 管理対象外）。

---

## ソースからのビルド

要件: Windows 10/11 x64、Rust（`x86_64-pc-windows-msvc`）、および **Visual Studio Build Tools**（C++ ワークロード / MSVC リンカ＋`build.rs` が必須とする Windows SDK `rc.exe`）

```powershell
git clone https://github.com/ussoewwin/CodeVoiceInput-Rust.git
cd CodeVoiceInput-Rust
cargo build --release
copy target\release\code-voice-input.exe .\code-voice-input.exe
copy target\release\code-voice-input-mcp.exe .\code-voice-input-mcp.exe
```

## MCP サーバー（stdio 連携）

`code-voice-input-mcp.exe` は、通常権限で動作するネイティブ Rust 製 stdio **Model Context Protocol (MCP)** サーバー（`JSON-RPC 2.0`、`2024-11-05` / `2025-03-26`）です。

- 管理者権限 GUI（`code-voice-input.exe`）起動中は、認証付きローカルループバック NDJSON IPC（`127.0.0.1:0`、`ipc.json`）経由で録音制御・モデル切替・設定変更・辞書リロード・UIPI 対応貼り付けを連携します。
- GUI 未起動時でも、スタンドアロンツール（`get_status` / `list_models` / `get_config` / `update_config` / `rescan_dirs` / `get_vocab` / `edit_vocab` / `restore_vocab_backup` / `test_vocab` / `get_history` / `transcribe_wav` / `launch_gui`）はそのまま動作します。

### クライアント設定例（`mcp_config.json`）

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

### 提供ツール（18 種）

| ツール | 動作形態 | 説明 |
|---|---|---|
| `get_status` | 連携 / 単体 | 稼働状態・管理者権限・モデル・推論経路・VAD・現在のキー／動作設定・入力先・最新結果を取得 |
| `list_models` | 単体 / 連携 | 対応モデル一覧・ローカル取得状況・稼働中 `loaded` 状態・サイズ・対応機能を一覧表示 |
| `load_model` | GUI 連携 | ダウンロード済み ASR モデルを GUI へロード |
| `unload_model` | GUI 連携 | 実行中モデルをアンロードして VRAM 解放 |
| `start_recording` | GUI 連携 | マイク録音を開始 |
| `stop_recording` | GUI 連携 | 録音停止し、変換・自動入力結果の待機返却に対応 |
| `cancel_recording` | GUI 連携 | 変換せず録音をキャンセル |
| `transcribe_wav` | 単体 | ローカル WAV（16bit PCM / 32bit float）を CUDA/CPU + VAD + 辞書で直接変換 |
| `get_config` | 単体 | `config.json` を読取 |
| `update_config` | 連携 / 単体 | `config.json` を部分更新（`auto_scan_enabled` / `auto_scan_dirs` 対応、起動中は GUI・ホットキーフックへ即時反映） |
| `rescan_dirs` | 連携 / 単体 | `config.json` の `auto_scan_enabled` / `auto_scan_dirs` を再読込し、プロジェクト名を hotwords へ再スキャン |
| `get_vocab` | 単体 | `vocab.json` を読取（`query` 絞り込み・件数 `totals`・プロンプト枠使用数・バックアップ有無付き） |
| `edit_vocab` | 連携 / 単体 | ヒント語（既定で上位 35 語枠の先頭へ優先配置）・hotwords・置換ルール・検証＆重複統合付き `add_regex_rules`・ブロックリストを一括編集。保存前に `vocab.prev.json` へ 1 世代バックアップし GUI へ強制リロード |
| `restore_vocab_backup` | 連携 / 単体 | `vocab.prev.json` から `vocab.json` を復元（現行ファイルとスワップ）し GUI へ強制リロード |
| `test_vocab` | 単体 | 単一パス最長一致リテラル・正規表現・読み上げバージョン正規化の結果と `matched_rules` トレースをプレビュー |
| `get_history` | 単体 | `history.log` の最新行を取得（`only_transcriptions` / `query` / `limit` 対応、後処理で変化した行は `| RAW: ...` 付き） |
| `paste_text` | GUI 連携 | 昇格済み GUI 経由で直前の外部ウィンドウへ貼り付け |
| `launch_gui` | 単体 | `code-voice-input.exe` を UAC 昇格（`runas`）付きで起動 |

## CLI 診断コマンド

```powershell
# speech.cpp バックエンド・FlashAttention・デバイス情報の確認
.\code-voice-input.exe devices

# 9 項目の自己診断テスト
.\code-voice-input.exe --self-test
```

---

## ファイル構成

| ファイル | 役割 |
|---|---|
| `src/lib.rs` | GUI / MCP 両バイナリ共通のライブラリクレート |
| `src/main.rs` | GUI エントリポイント、単一インスタンス Mutex、`devices`、9 項目 `--self-test` |
| `src/mcp_main.rs` | 通常権限ネイティブ Rust stdio MCP サーバー（`code-voice-input-mcp.exe`、18 ツール） |
| `src/ipc.rs` | 認証付きローカルループバック NDJSON IPC（`127.0.0.1:0`、`ipc.json`） |
| `src/ui.rs` | `eframe`/`egui` 4 タブ GUI、バックグラウンドワーカー、自動入力・VRAM 管理 |
| `src/speech_asr.rs` | `speech.dll` C API バインディング、CUDA FlashAttention / CPU / Vulkan ルーティング、Silero VAD v6.2、モデル DL |
| `src/audio_in.rs` | ネイティブ `winmm.dll` 16kHz モノラル録音（`CALLBACK_EVENT`）、RMS・波形、無音トリミング |
| `src/win32_io.rs` | 純 Win32 FFI: `WH_KEYBOARD_LL` フック（ショートカット安全な `Left Ctrl` / `Right Ctrl`）、入力先フォーカス管理、段階的 `SendInput` `Ctrl+V`、UTF-16 クリップボード |
| `src/hud.rs` | 最前面・非フォーカス奪取型 Win32 GDI フローティング HUD |
| `src/tray.rs` | 純 Win32 タスクトレイ常駐アイコン（`Shell_NotifyIconW`）・最小化収納・右クリックメニュー |
| `src/vocab.rs` | ホットリロード対応辞書、1 世代バックアップ/復元、ディレクトリ自動スキャン、トレース付き単一パス置換・正規表現処理、プロンプトエコーガード |
| `src/config.rs` | 前方互換デフォルト付き JSON 設定管理 |

---

## 変更履歴

リリース履歴は [ja/CHANGELOG.md](CHANGELOG.md) を参照してください（最新: **v1.0.3**）。

---

## ライセンス

[MIT License](../LICENSE) で公開しています。同梱ランタイム・フォント・各モデルのライセンスについては [licenses/THIRD-PARTY-NOTICES.md](../licenses/THIRD-PARTY-NOTICES.md) を参照してください。
