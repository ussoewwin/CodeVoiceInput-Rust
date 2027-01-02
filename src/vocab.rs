use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use regex::RegexBuilder;
use serde::{Deserialize, Serialize};

pub const DEFAULT_PROMPT_TERM_LIMIT: usize = 35;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct VocabTraceStep {
    pub kind: String,
    pub rule: String,
    pub before: String,
    pub after: String,
}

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
    literal_regex: Option<regex::Regex>,
    literal_map: HashMap<String, String>,
    compiled_regex: Vec<(regex::Regex, String, String, String)>,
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
            literal_regex: None,
            literal_map: HashMap::new(),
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

    /// Unconditionally reload `vocab.json` from disk (avoids coarse NTFS mtime misses on rapid MCP edits).
    pub fn force_reload(&mut self) -> bool {
        let Ok(text) = fs::read_to_string(&self.path) else {
            return false;
        };
        let Ok(data) = serde_json::from_str::<VocabData>(&text) else {
            return false;
        };
        self.data = data;
        self.last_mtime = fs::metadata(&self.path).and_then(|m| m.modified()).ok();
        self.rebuild_cache();
        true
    }

    pub fn update_data(&mut self, data: VocabData) {
        self.data = data;
        self.rebuild_cache();
    }

    pub fn backup_path(&self) -> PathBuf {
        let stem = self
            .path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("vocab");
        self.path.with_file_name(format!("{stem}.prev.json"))
    }

    pub fn has_backup(&self) -> bool {
        self.backup_path().is_file()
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
        if self.path.is_file() {
            fs::copy(&self.path, self.backup_path())
                .map_err(|e| format!("failed to write vocab backup: {e}"))?;
        }
        fs::rename(&tmp, &self.path).map_err(|e| format!("failed to save vocab: {e}"))?;
        self.last_mtime = fs::metadata(&self.path).and_then(|m| m.modified()).ok();
        Ok(())
    }

    /// Restore `vocab.json` from the 1-generation `vocab.prev.json` backup.
    /// Swaps the current file into the backup slot so the restore itself is reversible.
    /// Returns `Ok(false)` when no backup file exists.
    pub fn restore_backup(&mut self) -> Result<bool, String> {
        let bak = self.backup_path();
        if !bak.is_file() {
            return Ok(false);
        }
        let text = fs::read_to_string(&bak)
            .map_err(|e| format!("failed to read vocab backup: {e}"))?;
        let restored: VocabData = serde_json::from_str(&text)
            .map_err(|e| format!("invalid JSON in vocab backup: {e}"))?;
        let json = serde_json::to_string_pretty(&restored)
            .map_err(|e| format!("failed to serialize restored vocab: {e}"))?;
        let tmp = self.path.with_extension("json.tmp");
        fs::write(&tmp, format!("{json}\n"))
            .map_err(|e| format!("failed to write temp restored vocab: {e}"))?;
        if self.path.is_file() {
            let bak_tmp = self.path.with_extension("prev.json.tmp");
            fs::copy(&self.path, &bak_tmp)
                .map_err(|e| format!("failed to stage current vocab for swap: {e}"))?;
            fs::rename(&tmp, &self.path)
                .map_err(|e| format!("failed to replace vocab with backup: {e}"))?;
            fs::rename(&bak_tmp, &bak)
                .map_err(|e| format!("failed to update vocab backup during swap: {e}"))?;
        } else {
            fs::rename(&tmp, &self.path)
                .map_err(|e| format!("failed to restore vocab from backup: {e}"))?;
        }
        self.data = restored;
        self.last_mtime = fs::metadata(&self.path).and_then(|m| m.modified()).ok();
        self.rebuild_cache();
        Ok(true)
    }

    pub fn rebuild_cache(&mut self) {
        let mut reps: Vec<(String, String)> = self
            .data
            .replacements
            .iter()
            .filter(|(k, _)| !k.is_empty())
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        reps.sort_by(|a, b| {
            b.0.chars()
                .count()
                .cmp(&a.0.chars().count())
                .then_with(|| a.0.cmp(&b.0))
        });

        self.literal_map = reps.iter().cloned().collect();
        self.literal_regex = if reps.is_empty() {
            None
        } else {
            let alt = reps
                .iter()
                .map(|(k, _)| regex::escape(k))
                .collect::<Vec<_>>()
                .join("|");
            RegexBuilder::new(&alt)
                .size_limit(20 * 1024 * 1024)
                .build()
                .ok()
        };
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
                    .map(|re| (re, r.pattern.clone(), r.replacement.clone(), r.flags.clone()))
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

    /// Active prompt terms sent to the ASR prompt (capped at `DEFAULT_PROMPT_TERM_LIMIT`).
    pub fn active_prompt_terms(&self) -> Vec<&str> {
        self.data
            .initial_prompt_terms
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .take(DEFAULT_PROMPT_TERM_LIMIT)
            .collect()
    }

    /// Trailing prompt terms beyond `DEFAULT_PROMPT_TERM_LIMIT` (still used in `build_keywords()`).
    pub fn truncated_prompt_terms(&self) -> Vec<&str> {
        self.data
            .initial_prompt_terms
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .skip(DEFAULT_PROMPT_TERM_LIMIT)
            .collect()
    }

    /// Clean, compact comma-separated list of top `DEFAULT_PROMPT_TERM_LIMIT` technical terms (no meta-sentence to avoid prompt echo).
    pub fn build_prompt(&self) -> String {
        self.active_prompt_terms().join(", ")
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

    fn apply_literal_replacements(&self, text: &str, trace: &mut Vec<VocabTraceStep>) -> String {
        if let Some(re) = &self.literal_regex {
            return re
                .replace_all(text, |caps: &regex::Captures| {
                    let matched = caps.get(0).map(|m| m.as_str()).unwrap_or("");
                    if let Some(dst) = self.literal_map.get(matched) {
                        trace.push(VocabTraceStep {
                            kind: if matched == dst.as_str() {
                                "literal_guard".to_string()
                            } else {
                                "literal".to_string()
                            },
                            rule: format!("{matched} -> {dst}"),
                            before: matched.to_string(),
                            after: dst.clone(),
                        });
                        dst.clone()
                    } else {
                        matched.to_string()
                    }
                })
                .into_owned();
        }
        if self.sorted_reps.is_empty() {
            return text.to_string();
        }
        let mut out = String::with_capacity(text.len());
        let mut i = 0usize;
        while i < text.len() {
            let rem = &text[i..];
            let mut matched_rule: Option<(&str, &str)> = None;
            for (src, dst) in &self.sorted_reps {
                if rem.starts_with(src.as_str()) {
                    matched_rule = Some((src.as_str(), dst.as_str()));
                    break;
                }
            }
            if let Some((src, dst)) = matched_rule {
                trace.push(VocabTraceStep {
                    kind: if src == dst {
                        "literal_guard".to_string()
                    } else {
                        "literal".to_string()
                    },
                    rule: format!("{src} -> {dst}"),
                    before: src.to_string(),
                    after: dst.to_string(),
                });
                out.push_str(dst);
                i += src.len();
            } else {
                let ch = rem.chars().next().unwrap();
                out.push(ch);
                i += ch.len_utf8();
            }
        }
        out
    }

    pub fn postprocess_with_trace(&self, raw: &str) -> (String, Vec<VocabTraceStep>) {
        let mut trace = Vec::new();
        let mut text = raw.trim().to_string();
        if text.is_empty() {
            return (String::new(), trace);
        }
        if self.blocklist.contains(&text) {
            trace.push(VocabTraceStep {
                kind: "blocklist".to_string(),
                rule: text.clone(),
                before: text,
                after: String::new(),
            });
            return (String::new(), trace);
        }
        if self.is_prompt_echo(&text) {
            trace.push(VocabTraceStep {
                kind: "prompt_echo".to_string(),
                rule: "prompt_echo_guard".to_string(),
                before: text,
                after: String::new(),
            });
            return (String::new(), trace);
        }
        let next = normalize_spoken_versions(&text);
        if next != text {
            trace.push(VocabTraceStep {
                kind: "spoken_version".to_string(),
                rule: "normalize_spoken_versions".to_string(),
                before: text,
                after: next.clone(),
            });
            text = next;
        }
        let next = normalize_kanji_numbers(&text);
        if next != text {
            trace.push(VocabTraceStep {
                kind: "kanji_number".to_string(),
                rule: "normalize_kanji_numbers".to_string(),
                before: text,
                after: next.clone(),
            });
            text = next;
        }
        text = self.apply_literal_replacements(&text, &mut trace);
        for (re, pattern, dst, flags) in &self.compiled_regex {
            let next = re.replace_all(&text, dst.as_str()).into_owned();
            if next != text {
                trace.push(VocabTraceStep {
                    kind: "regex".to_string(),
                    rule: format!("/{pattern}/{flags} -> {dst}"),
                    before: text,
                    after: next.clone(),
                });
                text = next;
            }
        }
        (text.trim().to_string(), trace)
    }

    pub fn postprocess(&self, raw: &str) -> String {
        self.postprocess_with_trace(raw).0
    }
}

fn kanji_digit(ch: char) -> Option<u32> {
    match ch {
        '〇' | '零' => Some(0),
        '一' => Some(1),
        '二' => Some(2),
        '三' => Some(3),
        '四' => Some(4),
        '五' => Some(5),
        '六' => Some(6),
        '七' => Some(7),
        '八' => Some(8),
        '九' => Some(9),
        _ => None,
    }
}

/// Parse a spoken unsigned integer at the start of `s`.
/// Returns `(normalized_digits, bytes_consumed)`.
fn parse_spoken_uint(s: &str) -> Option<(String, usize)> {
    // 1. ASCII / full-width decimal digits (preserve leading zeros for e.g. 01 if ASCII)
    let mut digit_buf = String::new();
    let mut end = 0usize;
    for (idx, ch) in s.char_indices() {
        if ch.is_ascii_digit() {
            digit_buf.push(ch);
            end = idx + ch.len_utf8();
        } else if ('０'..='９').contains(&ch) {
            let mapped = char::from_u32((ch as u32) - ('０' as u32) + ('0' as u32)).unwrap();
            digit_buf.push(mapped);
            end = idx + ch.len_utf8();
        } else {
            break;
        }
    }
    if !digit_buf.is_empty() {
        return Some((digit_buf, end));
    }

    // 2. Named katakana / hiragana numbers (longest-first to avoid prefix collisions)
    for (word, num) in [
        ("ファイブ", "5"),
        ("シックス", "6"),
        ("フォー", "4"),
        ("スリー", "3"),
        ("セブン", "7"),
        ("エイト", "8"),
        ("ナイン", "9"),
        ("キュウ", "9"),
        ("ゼロ", "0"),
        ("ぜろ", "0"),
        ("イチ", "1"),
        ("サン", "3"),
        ("ヨン", "4"),
        ("ロク", "6"),
        ("ナナ", "7"),
        ("シチ", "7"),
        ("ハチ", "8"),
        ("ワン", "1"),
        ("ツー", "2"),
        ("テン", "10"),
        ("ニ", "2"),
        ("ゴ", "5"),
    ] {
        if s.starts_with(word) {
            return Some((num.to_string(), word.len()));
        }
    }

    // 3. Kanji numbers: compound tens (十..九十九) or digit-by-digit (〇/零/一..九)
    let mut chars = s.char_indices().peekable();
    let &(_, first_ch) = chars.peek()?;
    if first_ch == '十' {
        let mut consumed = first_ch.len_utf8();
        chars.next();
        let mut val = 10u32;
        if let Some(&(idx, next_ch)) = chars.peek() {
            if let Some(d) = kanji_digit(next_ch) {
                if d >= 1 {
                    val += d;
                    consumed = idx + next_ch.len_utf8();
                }
            }
        }
        return Some((val.to_string(), consumed));
    }
    if let Some(first_d) = kanji_digit(first_ch) {
        let mut consumed = first_ch.len_utf8();
        chars.next();
        if let Some(&(_, next_ch)) = chars.peek() {
            if next_ch == '十' && first_d >= 1 {
                consumed += next_ch.len_utf8();
                chars.next();
                let mut val = first_d * 10;
                if let Some(&(idx2, ones_ch)) = chars.peek() {
                    if let Some(ones) = kanji_digit(ones_ch) {
                        if ones >= 1 {
                            val += ones;
                            consumed = idx2 + ones_ch.len_utf8();
                        }
                    }
                }
                return Some((val.to_string(), consumed));
            }
        }
        // Digit-by-digit Kanji sequence (e.g. 一四 -> 14, 一五 -> 15)
        let mut out = first_d.to_string();
        while let Some(&(idx, next_ch)) = chars.peek() {
            if let Some(d) = kanji_digit(next_ch) {
                out.push_str(&d.to_string());
                consumed = idx + next_ch.len_utf8();
                chars.next();
            } else {
                break;
            }
        }
        return Some((out, consumed));
    }

    None
}

/// Parse a fractional digit sequence after a decimal/dot separator (`点` / `ドット` / `.`).
/// Handles ASCII/full-width digits (preserving leading zeros), compound Kanji tens (`十五` -> `15`,
/// `九十五` -> `95`), and arbitrary-length mixed Kanji/katakana digit sequences (`零零一二五` -> `00125`,
/// `ゼロファイブ` -> `05`).
fn parse_spoken_fraction(s: &str) -> Option<(String, usize)> {
    // 1. ASCII / full-width decimal digits (preserve leading zeros)
    let mut digit_buf = String::new();
    let mut end = 0usize;
    for (idx, ch) in s.char_indices() {
        if ch.is_ascii_digit() {
            digit_buf.push(ch);
            end = idx + ch.len_utf8();
        } else if ('０'..='９').contains(&ch) {
            let mapped = char::from_u32((ch as u32) - ('０' as u32) + ('0' as u32)).unwrap();
            digit_buf.push(mapped);
            end = idx + ch.len_utf8();
        } else {
            break;
        }
    }
    if !digit_buf.is_empty() {
        return Some((digit_buf, end));
    }

    // 2. Compound Kanji ten (`十`..`九十九`, e.g. `九十五` -> `95`, `十五` -> `15`)
    //    when not immediately followed by another Kanji digit.
    {
        let mut chars = s.char_indices().peekable();
        if let Some(&(_, first_ch)) = chars.peek() {
            if first_ch == '十' {
                let mut consumed = first_ch.len_utf8();
                chars.next();
                let mut val = 10u32;
                if let Some(&(idx, next_ch)) = chars.peek() {
                    if let Some(d) = kanji_digit(next_ch) {
                        if d >= 1 {
                            val += d;
                            consumed = idx + next_ch.len_utf8();
                            chars.next();
                        }
                    }
                }
                let followed_by_digit = chars
                    .peek()
                    .and_then(|&(_, c)| kanji_digit(c))
                    .is_some();
                if !followed_by_digit {
                    return Some((val.to_string(), consumed));
                }
            } else if let Some(first_d) = kanji_digit(first_ch) {
                if first_d >= 1 {
                    let mut consumed = first_ch.len_utf8();
                    chars.next();
                    if let Some(&(_, next_ch)) = chars.peek() {
                        if next_ch == '十' {
                            consumed += next_ch.len_utf8();
                            chars.next();
                            let mut val = first_d * 10;
                            if let Some(&(idx2, ones_ch)) = chars.peek() {
                                if let Some(ones) = kanji_digit(ones_ch) {
                                    if ones >= 1 {
                                        val += ones;
                                        consumed = idx2 + ones_ch.len_utf8();
                                        chars.next();
                                    }
                                }
                            }
                            let followed_by_digit = chars
                                .peek()
                                .and_then(|&(_, c)| kanji_digit(c))
                                .is_some();
                            if !followed_by_digit {
                                return Some((val.to_string(), consumed));
                            }
                        }
                    }
                }
            }
        }
    }

    // 3. Arbitrary-length mixed Kanji / katakana single-digit sequence
    let mut out = String::new();
    let mut pos = 0usize;
    while pos < s.len() {
        let rem = &s[pos..];
        let mut matched = false;
        for (word, num) in [
            ("ファイブ", "5"),
            ("シックス", "6"),
            ("フォー", "4"),
            ("スリー", "3"),
            ("セブン", "7"),
            ("エイト", "8"),
            ("ナイン", "9"),
            ("キュウ", "9"),
            ("ゼロ", "0"),
            ("ぜろ", "0"),
            ("イチ", "1"),
            ("サン", "3"),
            ("ヨン", "4"),
            ("ロク", "6"),
            ("ナナ", "7"),
            ("シチ", "7"),
            ("ハチ", "8"),
            ("ワン", "1"),
            ("ツー", "2"),
        ] {
            if rem.starts_with(word) {
                out.push_str(num);
                pos += word.len();
                matched = true;
                break;
            }
        }
        if matched {
            continue;
        }
        let ch = rem.chars().next().unwrap();
        if let Some(d) = kanji_digit(ch) {
            out.push_str(&d.to_string());
            pos += ch.len_utf8();
            continue;
        }
        if ch == 'ニ' || ch == 'ゴ' {
            let next_ch = rem[ch.len_utf8()..].chars().next();
            let followed_by_kana = matches!(next_ch, Some(c) if ('ァ'..='ヶ').contains(&c) || c == 'ー');
            if !followed_by_kana {
                out.push(if ch == 'ニ' { '2' } else { '5' });
                pos += ch.len_utf8();
                continue;
            }
        }
        break;
    }

    if out.is_empty() {
        None
    } else {
        Some((out, pos))
    }
}

fn consume_dot_sep(s: &str) -> Option<usize> {
    for sep in ["ドット", "点", "."] {
        if s.starts_with(sep) {
            return Some(sep.len());
        }
    }
    None
}

fn consume_post_suffix(s: &str) -> Option<(String, usize)> {
    let mut off = 0usize;
    // Skip optional ASCII spaces before separator/post
    while let Some(ch) = s[off..].chars().next() {
        if ch == ' ' || ch == '\t' {
            off += ch.len_utf8();
        } else {
            break;
        }
    }
    // Optional dot separator (e.g. ".post2" / "点ポストツー")
    let sep_len = consume_dot_sep(&s[off..]).unwrap_or(0);
    if sep_len > 0 {
        off += sep_len;
        while let Some(ch) = s[off..].chars().next() {
            if ch == ' ' || ch == '\t' {
                off += ch.len_utf8();
            } else {
                break;
            }
        }
    }
    // Match "ポスト" or case-insensitive "post"
    let tail = &s[off..];
    let kw_len = if tail.starts_with("ポスト") {
        "ポスト".len()
    } else if tail
        .get(..4)
        .map(|p| p.eq_ignore_ascii_case("post"))
        .unwrap_or(false)
    {
        4
    } else {
        return None;
    };
    off += kw_len;
    while let Some(ch) = s[off..].chars().next() {
        if ch == ' ' || ch == '\t' {
            off += ch.len_utf8();
        } else {
            break;
        }
    }
    let (num, num_len) = parse_spoken_uint(&s[off..])?;
    let end = off + num_len;
    // Guard against matching mid-identifier (e.g. "post2abc")
    if let Some(next_ch) = s[end..].chars().next() {
        if next_ch.is_ascii_alphabetic() || next_ch == '_' {
            return None;
        }
    }
    Some((format!(".post{num}"), end))
}

fn has_version_prefix(emitted: &str) -> bool {
    let trimmed = emitted.trim_end_matches(|c: char| c == ' ' || c == '\t');
    let lower = trimmed.to_ascii_lowercase();
    for kw in [
        "バージョン",
        "version",
        "pytorch",
        "python",
        "windows",
        "torch",
        "cuda",
        "rust",
        "cu",
        "クーダ",
        "パイトーチ",
        "パイソン",
        "トーチ",
    ] {
        if lower.ends_with(kw) {
            return true;
        }
    }
    if lower.ends_with('v') {
        let before = &lower[..lower.len() - 1];
        match before.chars().next_back() {
            None => return true,
            Some(c) if !c.is_ascii_alphanumeric() && c != '_' => return true,
            _ => {}
        }
    }
    false
}

/// Normalize Japanese spoken version strings, PEP 440 `.postN` suffixes
/// (e.g. `一点三点一ポストツー` -> `1.3.1.post2`), and arbitrary-length spoken decimals
/// (e.g. `零点九五` -> `0.95`, `零点零零一二五` -> `0.00125`, `一点二五` -> `1.25`)
/// while avoiding false positives on ordinary prose like `一点だけ確認します` or `零点を取った`.
pub fn normalize_spoken_versions(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;

    while i < input.len() {
        let rem = &input[i..];
        if let Some((first_num, first_len)) = parse_spoken_uint(rem) {
            let mut pos = first_len;
            let mut parts = vec![first_num];
            while let Some(sep_len) = consume_dot_sep(&rem[pos..]) {
                if let Some((next_num, next_len)) = parse_spoken_fraction(&rem[pos + sep_len..]) {
                    parts.push(next_num);
                    pos += sep_len + next_len;
                } else {
                    break;
                }
            }
            if parts.len() >= 2 {
                let post = consume_post_suffix(&rem[pos..]);
                let is_zero_decimal = parts.len() == 2 && parts[0] == "0";
                let is_multi_digit_decimal = parts.len() == 2 && parts[1].len() >= 2;
                let is_version = parts.len() >= 3
                    || post.is_some()
                    || has_version_prefix(&out)
                    || is_zero_decimal
                    || is_multi_digit_decimal;
                if is_version {
                    out.push_str(&parts.join("."));
                    if let Some((post_str, post_len)) = post {
                        out.push_str(&post_str);
                        pos += post_len;
                    }
                    i += pos;
                    continue;
                }
            }
        }

        let ch = rem.chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

const KANJI_NUMBER_PREFIX_BLOCKLIST: &[char] = &['何', '数', '幾', '毎', '第', '小', '大'];

const KANJI_NUMBER_IDIOMS: &[&str] = &[
    // Multi-hundred idioms (longest first for safe matching)
    "二百二十日",
    "二百十日",
    "五百羅漢",
    "三百代言",
    "八百長",
    "八百屋",
    "八百万",
    // 百 idioms
    "百貨",
    "百科",
    "百均",
    "百姓",
    "百戦",
    "百聞",
    "百発",
    "百害",
    "百歩",
    "百出",
    "百花",
    "百計",
    "百分",
    "百年",
    "百人",
    "百点",
    "百済",
    "百合",
    "百鬼",
    "百舌",
    "百葉",
    "百折",
    "百獣",
    "百態",
    // 千 idioms
    "千葉",
    "千代",
    "千差",
    "千載",
    "千変",
    "千秋",
    "千鳥",
    "千切",
    "千尋",
    "千客",
    "千慮",
    "千金",
    "千両",
    "千羽",
    "千手",
    "千本",
    "千曲",
    "千住",
    "千歳",
    "千駄",
    "千早",
    "千日",
    "千枚",
    "千軍",
    "千里",
    "千年",
    "千万",
    // 万 idioms
    "万が一",
    "万一",
    "万全",
    "万端",
    "万能",
    "万事",
    "万歳",
    "万国",
    "万博",
    "万年",
    "万引",
    "万病",
    "万感",
    "万華",
    "万代",
    "万葉",
    "万象",
    "万有",
    "万雷",
    "万策",
    "万死",
    "万障",
    "万難",
    "万民",
    "万世",
    "万古",
    "万別",
    "万丈",
    "万般",
    "万遍",
    "万々",
];

const BARE_UNIT_CONTEXT_PREFIXES: &[&str] = &[
    "サイズ", "幅", "高さ", "横", "縦", "最大", "最小", "上限", "下限", "約", "計", "合計",
    "全", "残り", "を", "に", "は", "が", "で", "から", "まで",
];

const BARE_UNIT_CONTEXT_SUFFIXES: &[&str] = &[
    "px", "ピクセル", "MB", "GB", "KB", "TB", "ms", "ミリ秒", "秒", "分", "時間", "回", "件",
    "行", "文字", "個", "枚", "倍", "%", "パーセント", "に", "へ", "で", "から", "まで", "を",
    "は", "が", "、", "。", "！", "？",
];

fn is_kanji_num_char(ch: char) -> bool {
    kanji_digit(ch).is_some() || matches!(ch, '十' | '百' | '千' | '万')
}

/// Parse a Japanese place-value Kanji section in `1..=9999` with strictly monotonic places
/// (`千`, `百`, `十`, ones). Returns `(value, bytes_consumed, has_hundred_or_thousand)`.
fn parse_kanji_section(s: &str) -> Option<(u64, usize, bool)> {
    let mut chars = s.char_indices().peekable();
    let mut pos = 0usize;
    let mut total = 0u64;
    let mut has_hundred_or_thousand = false;
    let mut max_place = u64::MAX; // strictly decreasing: 1000 > 100 > 10 > 1
    let mut pending_digit: Option<u64> = None;

    while let Some(&(idx, ch)) = chars.peek() {
        if let Some(d) = kanji_digit(ch) {
            if pending_digit.is_some() || d == 0 {
                break;
            }
            if max_place <= 1 {
                break;
            }
            pending_digit = Some(d as u64);
            pos = idx + ch.len_utf8();
            chars.next();
            continue;
        }
        let place = match ch {
            '千' => 1000u64,
            '百' => 100u64,
            '十' => 10u64,
            _ => break,
        };
        if place >= max_place {
            break;
        }
        let mult = pending_digit.take().unwrap_or(1);
        total += mult * place;
        if place >= 100 {
            has_hundred_or_thousand = true;
        }
        max_place = place;
        pos = idx + ch.len_utf8();
        chars.next();
    }

    if let Some(d) = pending_digit {
        if max_place > 1 {
            total += d;
        }
    }

    if pos == 0 || total == 0 {
        None
    } else {
        Some((total, pos, has_hundred_or_thousand))
    }
}

/// Parse a compound Kanji number containing `百`, `千`, or `万` (up to `9999万9999`).
/// Returns `(value, bytes_consumed, char_count)`.
fn parse_kanji_compound_number(s: &str) -> Option<(u64, usize, usize)> {
    let (mut val, mut consumed, has_ht) = parse_kanji_section(s)?;
    let mut has_man = false;
    if s[consumed..].starts_with('万') {
        has_man = true;
        val = val.checked_mul(10_000)?;
        consumed += '万'.len_utf8();
        if let Some((tail_val, tail_len, _)) = parse_kanji_section(&s[consumed..]) {
            val = val.checked_add(tail_val)?;
            consumed += tail_len;
        }
    } else if !has_ht {
        return None;
    }

    let char_count = s[..consumed].chars().count();
    if has_man && char_count < 2 {
        return None;
    }
    if let Some(next_ch) = s[consumed..].chars().next() {
        if is_kanji_num_char(next_ch) {
            return None;
        }
    }
    Some((val, consumed, char_count))
}

/// Normalize compound Japanese Kanji numbers containing `百`, `千`, or `万`
/// (e.g. `三百二十五` -> `325`, `千二百三十四` -> `1234`, `一万二千三百四十五` -> `12345`)
/// while preserving common idioms (`八百屋`, `百科`, `千葉`, `万死`, `何百回`, etc.).
pub fn normalize_kanji_numbers(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;

    while i < input.len() {
        let rem = &input[i..];

        // Copy known idioms verbatim so trailing characters cannot be partially converted.
        if let Some(idiom) = KANJI_NUMBER_IDIOMS.iter().find(|w| rem.starts_with(*w)) {
            out.push_str(idiom);
            i += idiom.len();
            continue;
        }

        let prev_char = out.chars().next_back();
        let blocked_prefix = matches!(prev_char, Some(c) if KANJI_NUMBER_PREFIX_BLOCKLIST.contains(&c));

        if !blocked_prefix {
            if let Some((val, consumed, char_count)) = parse_kanji_compound_number(rem) {
                if char_count == 1 {
                    let has_ctx_prefix = BARE_UNIT_CONTEXT_PREFIXES
                        .iter()
                        .any(|p| out.ends_with(p));
                    let tail = &rem[consumed..];
                    let has_ctx_suffix = tail.is_empty()
                        || BARE_UNIT_CONTEXT_SUFFIXES
                            .iter()
                            .any(|sfx| tail.starts_with(sfx));
                    if has_ctx_prefix && has_ctx_suffix {
                        out.push_str(&val.to_string());
                        i += consumed;
                        continue;
                    }
                } else {
                    out.push_str(&val.to_string());
                    i += consumed;
                    continue;
                }
            }
        }

        let ch = rem.chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_spoken_versions_without_false_positives() {
        assert_eq!(
            normalize_spoken_versions(
                "繰り返し確認するが、現在の一点三点一ポストツーを前提にするならば、このパッチは削除できるんだな。"
            ),
            "繰り返し確認するが、現在の1.3.1.post2を前提にするならば、このパッチは削除できるんだな。"
        );
        assert_eq!(normalize_spoken_versions("二点十五点零ポストワン"), "2.15.0.post1");
        assert_eq!(normalize_spoken_versions("二点一五点ゼロポストワン"), "2.15.0.post1");
        assert_eq!(normalize_spoken_versions("三点十四点十一"), "3.14.11");
        assert_eq!(normalize_spoken_versions("四点二点一ポストスリー"), "4.2.1.post3");
        assert_eq!(normalize_spoken_versions("一点ゼロ点一"), "1.0.1");
        assert_eq!(normalize_spoken_versions("CUDA十三点五とPython三点一四"), "CUDA13.5とPython3.14");
        assert_eq!(normalize_spoken_versions("1.3.1 post 3と1.3.1ポストツー"), "1.3.1.post3と1.3.1.post2");
        assert_eq!(
            normalize_spoken_versions("一点だけ確認します。三点あります。"),
            "一点だけ確認します。三点あります。"
        );
        assert_eq!(normalize_spoken_versions("一点二だけ確認"), "一点二だけ確認");
    }

    #[test]
    fn normalizes_spoken_decimals_without_false_positives() {
        assert_eq!(
            normalize_spoken_versions("零点九五を下回ったってことか。"),
            "0.95を下回ったってことか。"
        );
        assert_eq!(normalize_spoken_versions("零点零零一二五"), "0.00125");
        assert_eq!(
            normalize_spoken_versions("ゼロ点八七五とゼロ点ゼロファイブと〇点五"),
            "0.875と0.05と0.5"
        );
        assert_eq!(
            normalize_spoken_versions("零点九十五と一点二五と三点一四一五九"),
            "0.95と1.25と3.14159"
        );
        assert_eq!(normalize_spoken_versions("零点を取った"), "零点を取った");
        assert_eq!(
            normalize_spoken_versions("一点だけ確認します。一点二だけ確認"),
            "一点だけ確認します。一点二だけ確認"
        );
    }

    #[test]
    fn normalizes_compound_kanji_numbers_without_false_positives() {
        assert_eq!(
            normalize_kanji_numbers("サイズを三百に変更して"),
            "サイズを300に変更して"
        );
        assert_eq!(
            normalize_kanji_numbers("三百二十五と千二百三十四と四千九十六と一万二千三百四十五"),
            "325と1234と4096と12345"
        );
        assert_eq!(
            normalize_kanji_numbers("百二十八と五百十二と千九百二十と一千万"),
            "128と512と1920と10000000"
        );
        assert_eq!(
            normalize_kanji_numbers("サイズを百に変更して約千件を確認"),
            "サイズを100に変更して約1000件を確認"
        );
        let idioms = "八百屋と八百長と百科事典と百均と何百回と数千件と千葉と万死に値するとは残念千万と十分に確認";
        assert_eq!(normalize_kanji_numbers(idioms), idioms);
    }

    fn make_test_mgr(data: VocabData) -> VocabManager {
        let mut mgr = VocabManager {
            path: PathBuf::from("vocab.json"),
            data,
            scanned_repos: Vec::new(),
            last_mtime: None,
            sorted_reps: Vec::new(),
            literal_regex: None,
            literal_map: HashMap::new(),
            compiled_regex: Vec::new(),
            blocklist: HashSet::new(),
        };
        mgr.rebuild_cache();
        mgr
    }

    #[test]
    fn single_pass_literal_replacements_do_not_cascade() {
        let mut data = VocabData {
            replacements: BTreeMap::new(),
            regex_replacements: Vec::new(),
            ..VocabData::default()
        };
        data.replacements
            .insert("ダウンローダー".to_string(), "ダウンローダー".to_string());
        data.replacements
            .insert("ローダー".to_string(), "Loader".to_string());
        data.replacements
            .insert("alpha".to_string(), "beta".to_string());
        data.replacements
            .insert("beta".to_string(), "gamma".to_string());
        let mgr = make_test_mgr(data);

        assert_eq!(
            mgr.postprocess("ダウンローダーとHSWQローダー"),
            "ダウンローダーとHSWQLoader"
        );
        assert_eq!(mgr.postprocess("alpha and beta"), "beta and gamma");
    }

    #[test]
    fn postprocess_with_trace_reports_all_stages() {
        let mut data = VocabData {
            replacements: BTreeMap::new(),
            regex_replacements: vec![RegexRule {
                pattern: r"(^|[^A-Za-z0-9_])lead\s+me($|[^A-Za-z0-9_])".to_string(),
                replacement: "${1}README${2}".to_string(),
                flags: "i".to_string(),
            }],
            hallucination_blocklist: vec!["ご視聴ありがとうございました。".to_string()],
            ..VocabData::default()
        };
        data.replacements
            .insert("ダウンローダー".to_string(), "ダウンローダー".to_string());
        data.replacements
            .insert("縫着".to_string(), "Nunchaku".to_string());
        let mgr = make_test_mgr(data);

        let (out, trace) = mgr.postprocess_with_trace("ダウンローダーと縫着とlead meの一点三点一ポストツーと三百二十五");
        assert_eq!(out, "ダウンローダーとNunchakuとREADMEの1.3.1.post2と325");
        let kinds: Vec<&str> = trace.iter().map(|s| s.kind.as_str()).collect();
        assert!(kinds.contains(&"spoken_version"));
        assert!(kinds.contains(&"kanji_number"));
        assert!(kinds.contains(&"literal_guard"));
        assert!(kinds.contains(&"literal"));
        assert!(kinds.contains(&"regex"));

        let (blocked, btrace) = mgr.postprocess_with_trace("ご視聴ありがとうございました。");
        assert_eq!(blocked, "");
        assert_eq!(btrace.len(), 1);
        assert_eq!(btrace[0].kind, "blocklist");
    }

    #[test]
    fn save_creates_prev_backup_and_restore_recovers_it() {
        let unique = format!(
            "code_voice_input_vocab_bak_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let dir = std::env::temp_dir().join(unique);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("vocab.json");

        let mut mgr = VocabManager::load_or_create(&path, false, &[]);
        mgr.data
            .replacements
            .insert("original_key".to_string(), "original_val".to_string());
        mgr.save().unwrap();
        assert!(mgr.has_backup());

        // Second save snapshots the version containing original_key into vocab.prev.json.
        mgr.data
            .replacements
            .insert("second_key".to_string(), "second_val".to_string());
        mgr.data.replacements.remove("original_key");
        mgr.save().unwrap();
        assert!(mgr.backup_path().is_file());
        assert!(!mgr.data.replacements.contains_key("original_key"));
        assert!(mgr.data.replacements.contains_key("second_key"));

        // Restore recovers original_key and swaps second_key into vocab.prev.json.
        assert!(mgr.restore_backup().unwrap());
        assert!(mgr.data.replacements.contains_key("original_key"));
        assert!(!mgr.data.replacements.contains_key("second_key"));

        // Restoring again swaps back to second_key.
        assert!(mgr.restore_backup().unwrap());
        assert!(!mgr.data.replacements.contains_key("original_key"));
        assert!(mgr.data.replacements.contains_key("second_key"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn prompt_term_limit_and_truncation() {
        let terms: Vec<String> = (1..=40).map(|i| format!("term_{i}")).collect();
        let data = VocabData {
            initial_prompt_terms: terms,
            ..VocabData::default()
        };
        let mgr = make_test_mgr(data);

        assert_eq!(mgr.active_prompt_terms().len(), DEFAULT_PROMPT_TERM_LIMIT);
        assert_eq!(mgr.truncated_prompt_terms().len(), 5);
        let prompt = mgr.build_prompt();
        assert!(prompt.contains("term_1"));
        assert!(prompt.contains("term_35"));
        assert!(!prompt.contains("term_36"));
    }
}
