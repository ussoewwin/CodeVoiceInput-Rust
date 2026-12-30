use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use regex::RegexBuilder;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegexRule {
    pub pattern: String,
    pub replacement: String,
    #[serde(default)]
    pub flags: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct VocabData {
    pub prompt_prefix: String,
    pub initial_prompt_terms: Vec<String>,
    pub extra_hotwords: Vec<String>,
    pub replacements: BTreeMap<String, String>,
    pub regex_replacements: Vec<RegexRule>,
    pub hallucination_blocklist: Vec<String>,
}

impl Default for VocabData {
    fn default() -> Self {
        let s = |v: &str| v.to_string();
        let initial_prompt_terms = [
            "Nunchaku", "ComfyUI", "HSWQ", "PhotoCraft", "craft-libs", "AutoClaw",
            "Antigravity", "Rust", "Cargo", "QwenImage", "QwenImageLoraLoader",
            "NunchakuFluxLoraStacker", "LoRA Loader", "Flux", "Irodori-Rust", "Irodori-TTS",
            "FlashAttention", "SageAttention", "SpargeAttn", "TensorRT", "NVFP4", "FP8",
            "CUDA", "PyTorch", "MCP", "GitHub", "Hugging Face", "ModelPatcher",
            "purge_cache", "purge_nunchaku_models", "LoRA", "ControlNet", "SeedVR2",
            "KandinskySR", "WinkyUpscaler", "speech.cpp", "GGUF", "python_embeded",
            "Forge", "A1111", "IOPaint", "PhantomSwap", "Ollama", "Whisper", "venv",
            "commit", "push", "pull", "merge", "branch", "PR", "release", "clippy",
        ]
        .into_iter()
        .map(s)
        .collect();

        let extra_hotwords = [
            "git", "diff", "stash", "rebase", "pytest", "pip", "wheel", "whl", "VRAM", "OOM",
            "quantize", "safetensors", "checkpoint", "workflow", "node", "batch", "async",
            "JSON", "YAML", "TOML", "PowerShell", "Windows", "WSL2", "MSVC", "cuDNN",
            "Blackwell", "RTX", "API", "CLI", "GUI", "UI", "UX", "README", "CHANGELOG",
            "SKILL.md", "AGENTS.md",
        ]
        .into_iter()
        .map(s)
        .collect();

        let mut replacements = BTreeMap::new();
        for (k, v) in [
            ("縫着", "Nunchaku"),
            ("ぬんちゃく", "Nunchaku"),
            ("ヌンチャク", "Nunchaku"),
            ("ナンチャク", "Nunchaku"),
            ("ラスト版", "Rust版"),
            ("ラスト言語", "Rust言語"),
            ("ラストで", "Rustで"),
            ("ラスト化", "Rust化"),
            ("ラスト製", "Rust製"),
            ("ラストの", "Rustの"),
            ("ラストという言語", "Rustという言語"),
            ("ルスト", "Rust"),
            ("Lastの", "Rustの"),
            ("Last版", "Rust版"),
            ("Lastで", "Rustで"),
            ("Last言語", "Rust言語"),
            ("Last化", "Rust化"),
            ("彩りラスト", "Irodori-Rust"),
            ("イロドリラスト", "Irodori-Rust"),
            ("彩りTTS", "Irodori-TTS"),
            ("救援イメージ", "QwenImage"),
            ("求援イメージ", "QwenImage"),
            ("キューエンイメージ", "QwenImage"),
            ("クウェンイメージ", "QwenImage"),
            ("ロラローダ", "LoRA Loader"),
            ("ロラローダー", "LoRA Loader"),
            ("ローラーローダー", "LoRA Loader"),
            ("ローラローダー", "LoRA Loader"),
            ("ロラスタッカー", "LoRA Stacker"),
            ("ローラスタッカー", "LoRA Stacker"),
            ("フラックス", "Flux"),
            ("コンフィーUI", "ComfyUI"),
            ("コンフィUI", "ComfyUI"),
            ("コンフィーユーアイ", "ComfyUI"),
            ("コンフィユーアイ", "ComfyUI"),
            ("カンフィーUI", "ComfyUI"),
            ("フォトクラフト", "PhotoCraft"),
            ("クラフトリブス", "craft-libs"),
            ("クラフトリブズ", "craft-libs"),
            ("オートクロー", "AutoClaw"),
            ("オートクロウ", "AutoClaw"),
            ("アンチグラビティ", "Antigravity"),
            ("アンティグラビティ", "Antigravity"),
            ("フラッシュアテンション", "FlashAttention"),
            ("セージアテンション", "SageAttention"),
            ("スパージアテンション", "SpargeAttn"),
            ("テンサーRT", "TensorRT"),
            ("テンサーアールティー", "TensorRT"),
            ("パイトーチ", "PyTorch"),
            ("ギットハブ", "GitHub"),
            ("カーゴ", "Cargo"),
            ("ハギングフェイス", "Hugging Face"),
            ("エムシーピー", "MCP"),
            ("エムアイティー", "MIT"),
            ("グーイ", "GUI"),
            ("リードミー", "README"),
            ("ピング", "PNG"),
            ("左聞き", "左利き"),
            ("右聞き", "右利き"),
            ("ブイラム", "VRAM"),
            ("クーダ", "CUDA"),
            ("エイチエスダブリューキュー", "HSWQ"),
            ("エヌブイエフピーフォー", "NVFP4"),
            ("エフピーエイト", "FP8"),
            ("パージキャッシュ", "purge_cache"),
            ("モデルパッチャー", "ModelPatcher"),
            ("パイソンエンベデッド", "python_embeded"),
            ("ファスターウィスパー", "faster-whisper"),
            ("オラマ", "Ollama"),
        ] {
            replacements.insert(s(k), s(v));
        }

        let regex_replacements = vec![
            RegexRule { pattern: r"(^|[^A-Za-z0-9_])nun\s*chaku($|[^A-Za-z0-9_])".into(), replacement: "${1}Nunchaku${2}".into(), flags: "i".into() },
            RegexRule { pattern: r"(^|[^A-Za-z0-9_])comfy\s*ui($|[^A-Za-z0-9_])".into(), replacement: "${1}ComfyUI${2}".into(), flags: "i".into() },
            RegexRule { pattern: r"(^|[^A-Za-z0-9_])photo\s*craft($|[^A-Za-z0-9_])".into(), replacement: "${1}PhotoCraft${2}".into(), flags: "i".into() },
            RegexRule { pattern: r"(^|[^A-Za-z0-9_])h\s*s\s*w\s*q($|[^A-Za-z0-9_])".into(), replacement: "${1}HSWQ${2}".into(), flags: "i".into() },
            RegexRule { pattern: r"(^|[^A-Za-z0-9_])auto\s*claw($|[^A-Za-z0-9_])".into(), replacement: "${1}AutoClaw${2}".into(), flags: "i".into() },
            RegexRule { pattern: r"(^|[^A-Za-z0-9_])flash\s*attention($|[^A-Za-z0-9_])".into(), replacement: "${1}FlashAttention${2}".into(), flags: "i".into() },
            RegexRule { pattern: r"(^|[^A-Za-z0-9_])RUST($|[^A-Za-z0-9_])".into(), replacement: "${1}Rust${2}".into(), flags: "".into() },
            RegexRule { pattern: r"(^|[^A-Za-z0-9_])qwen\s*image($|[^A-Za-z0-9_])".into(), replacement: "${1}QwenImage${2}".into(), flags: "i".into() },
            RegexRule { pattern: r"(^|[^A-Za-z0-9_])lora\s*loader($|[^A-Za-z0-9_])".into(), replacement: "${1}LoRA Loader${2}".into(), flags: "i".into() },
            RegexRule { pattern: r"(^|[^A-Za-z0-9_])lead\s+me($|[^A-Za-z0-9_])".into(), replacement: "${1}README${2}".into(), flags: "i".into() },
        ];

        let hallucination_blocklist = [
            "ご視聴ありがとうございました。",
            "ご視聴ありがとうございました",
            "チャンネル登録お願いします。",
            "チャンネル登録よろしくお願いします。",
            "字幕",
            "おやすみなさい。",
        ]
        .into_iter()
        .map(s)
        .collect();

        Self {
            prompt_prefix: String::new(),
            initial_prompt_terms,
            extra_hotwords,
            replacements,
            regex_replacements,
            hallucination_blocklist,
        }
    }
}

pub struct VocabManager {
    pub path: PathBuf,
    pub data: VocabData,
    pub scanned_repos: Vec<String>,
    last_mtime: Option<SystemTime>,
    sorted_reps: Vec<(String, String)>,
    compiled_regex: Vec<(regex::Regex, String)>,
    blocklist: HashSet<String>,
}

impl VocabManager {
    pub fn load_or_create(path: &Path, auto_scan_enabled: bool, scan_dirs: &[String]) -> Self {
        let data = if path.is_file() {
            fs::read_to_string(path)
                .ok()
                .and_then(|t| serde_json::from_str::<VocabData>(&t).ok())
                .unwrap_or_default()
        } else {
            let d = VocabData::default();
            if let Ok(json) = serde_json::to_string_pretty(&d) {
                if let Some(parent) = path.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                let _ = fs::write(path, format!("{json}\n"));
            }
            d
        };
        let last_mtime = fs::metadata(path).and_then(|m| m.modified()).ok();

        let mut mgr = Self {
            path: path.to_path_buf(),
            data,
            scanned_repos: Vec::new(),
            last_mtime,
            sorted_reps: Vec::new(),
            compiled_regex: Vec::new(),
            blocklist: HashSet::new(),
        };
        mgr.rebuild_cache();
        if auto_scan_enabled {
            mgr.rescan_dirs(scan_dirs);
        }
        mgr
    }

    pub fn reload_if_changed(&mut self) -> bool {
        let Ok(meta) = fs::metadata(&self.path) else {
            return false;
        };
        let Ok(mtime) = meta.modified() else {
            return false;
        };
        if self.last_mtime == Some(mtime) {
            return false;
        }
        if let Ok(text) = fs::read_to_string(&self.path) {
            if let Ok(data) = serde_json::from_str::<VocabData>(&text) {
                self.data = data;
                self.last_mtime = Some(mtime);
                self.rebuild_cache();
                return true;
            }
        }
        false
    }

    pub fn update_data(&mut self, data: VocabData) {
        self.data = data;
        self.rebuild_cache();
    }

    pub fn save(&mut self) -> Result<(), String> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("failed to create vocab dir: {e}"))?;
        }
        let json = serde_json::to_string_pretty(&self.data)
            .map_err(|e| format!("failed to serialize vocab: {e}"))?;
        let tmp = self.path.with_extension("json.tmp");
        fs::write(&tmp, format!("{json}\n"))
            .map_err(|e| format!("failed to write temp vocab: {e}"))?;
        fs::rename(&tmp, &self.path).map_err(|e| format!("failed to save vocab: {e}"))?;
        self.last_mtime = fs::metadata(&self.path).and_then(|m| m.modified()).ok();
        Ok(())
    }

    pub fn rebuild_cache(&mut self) {
        let mut reps: Vec<(String, String)> = self
            .data
            .replacements
            .iter()
            .filter(|(k, _)| !k.is_empty())
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        reps.sort_by(|a, b| b.0.chars().count().cmp(&a.0.chars().count()));
        self.sorted_reps = reps;

        self.compiled_regex = self
            .data
            .regex_replacements
            .iter()
            .filter(|r| !r.pattern.trim().is_empty())
            .filter_map(|r| {
                let ci = r.flags.to_ascii_lowercase().contains('i');
                RegexBuilder::new(&r.pattern)
                    .case_insensitive(ci)
                    .build()
                    .ok()
                    .map(|re| (re, r.replacement.clone()))
            })
            .collect();

        self.blocklist = self
            .data
            .hallucination_blocklist
            .iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
    }

    pub fn rescan_dirs(&mut self, scan_dirs: &[String]) {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for dir in scan_dirs {
            let root = Path::new(dir);
            if !root.is_dir() {
                continue;
            }
            if let Ok(entries) = fs::read_dir(root) {
                let mut names: Vec<String> = entries
                    .flatten()
                    .filter(|e| e.path().is_dir())
                    .filter_map(|e| e.file_name().into_string().ok())
                    .collect();
                names.sort();
                for name in names {
                    let trimmed = name.trim();
                    if trimmed.is_empty() || trimmed.starts_with('.') || trimmed.starts_with('_') {
                        continue;
                    }
                    let len = trimmed.chars().count();
                    if !(2..=40).contains(&len) {
                        continue;
                    }
                    let key = trimmed.to_ascii_lowercase();
                    if seen.insert(key) {
                        out.push(trimmed.to_string());
                    }
                }
            }
        }
        self.scanned_repos = out;
    }

    /// Clean, compact comma-separated list of top 35 technical terms (no meta-sentence to avoid prompt echo).
    pub fn build_prompt(&self) -> String {
        let terms: Vec<&str> = self
            .data
            .initial_prompt_terms
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .take(35)
            .collect();
        terms.join(", ")
    }

    /// Returns newline-separated keywords suitable for `speech.cpp` `keywords` option.
    pub fn build_keywords(&self) -> String {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for term in self
            .data
            .initial_prompt_terms
            .iter()
            .chain(self.data.extra_hotwords.iter())
            .chain(self.scanned_repos.iter())
        {
            let t = term.trim();
            if t.is_empty() {
                continue;
            }
            if seen.insert(t.to_ascii_lowercase()) {
                out.push(t);
            }
        }
        out.join("\n")
    }

    fn is_prompt_echo(&self, text: &str) -> bool {
        let trimmed = text.trim();
        if trimmed.starts_with("プログラミング・AI開発") {
            return true;
        }
        let parts: Vec<&str> = trimmed.split(',').map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
        if parts.len() >= 4 {
            let term_set: HashSet<String> = self
                .data
                .initial_prompt_terms
                .iter()
                .map(|t| t.trim().to_ascii_lowercase())
                .collect();
            let hits = parts
                .iter()
                .filter(|p| term_set.contains(&p.to_ascii_lowercase()))
                .count();
            let has_ja_grammar = ['は', 'が', 'を', 'に', 'で', 'と', 'の', 'て', 'た', 'だ', '。']
                .iter()
                .any(|c| trimmed.contains(*c));
            if hits >= 4 && !has_ja_grammar {
                return true;
            }
        }
        false
    }

    pub fn postprocess(&self, raw: &str) -> String {
        let mut text = raw.trim().to_string();
        if text.is_empty() {
            return String::new();
        }
        if self.blocklist.contains(&text) || self.is_prompt_echo(&text) {
            return String::new();
        }
        for (src, dst) in &self.sorted_reps {
            if text.contains(src.as_str()) {
                text = text.replace(src.as_str(), dst.as_str());
            }
        }
        for (re, dst) in &self.compiled_regex {
            text = re.replace_all(&text, dst.as_str()).into_owned();
        }
        text.trim().to_string()
    }
}
