//! Native `speech.cpp` C ABI wrapper with CUDA FlashAttention (`GGML_CUDA_FA`) runtime resolution.
//!
//! Modeled directly on `Irodori-Rust` (`src/store.rs` and `src/speech.rs`).

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::fs;
use std::io::{BufRead, BufReader};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use libloading::Library;

const SPEECH_OK: c_int = 0;
const SPEECH_DEVICE_CPU: c_int = 0;
const SPEECH_DEVICE_GPU: c_int = 1;
const SPEECH_DEVICE_IGPU: c_int = 2;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone)]
pub struct DeviceInfo {
    pub name: String,
    pub description: String,
    pub kind: String,
    pub total_bytes: u64,
    pub free_bytes: u64,
}

#[derive(Debug, Clone)]
pub struct RuntimeBackend {
    pub dir: PathBuf,
    pub is_cuda: bool,
    pub flash_attention: bool,
    pub cublas_compute: String,
}

impl RuntimeBackend {
    pub fn badge_text(&self, active_device: Option<&str>) -> String {
        if let Some(d) = active_device {
            if d.eq_ignore_ascii_case("cpu") {
                return "CPU (VRAM 0) · 高速 FastConformer".to_string();
            }
        }
        let dev = active_device.unwrap_or(if self.is_cuda { "CUDA0" } else { "Vulkan/CPU" });
        if self.is_cuda {
            format!(
                "{dev} · FlashAttention (GGML_CUDA_FA) · {}/MMQ-Q8",
                self.cublas_compute.to_ascii_uppercase()
            )
        } else {
            format!("{dev} · Vulkan/CPU フォールバック")
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ModelCatalogEntry {
    pub id: &'static str,
    pub label: &'static str,
    pub size_label: &'static str,
    pub description: &'static str,
    pub file_hints: &'static [&'static str],
    pub supports_prompt: bool,
    pub supports_keywords: bool,
    pub prefer_cpu: bool,
    pub languages: &'static str,
}

pub const MODEL_CATALOG: &[ModelCatalogEntry] = &[
    ModelCatalogEntry {
        id: "qwen3-asr-0.6b:q8_0",
        label: "Qwen3-ASR 0.6B (Q8_0)",
        size_label: "0.84 GB",
        description: "日英多言語・高速・FlashAttention CUDA 最適（既定）",
        file_hints: &["qwen3-asr-0.6b", "q8_0"],
        supports_prompt: true,
        supports_keywords: false,
        prefer_cpu: false,
        languages: "ja / en / 多言語",
    },
    ModelCatalogEntry {
        id: "qwen3-asr-1.7b:q8_0",
        label: "Qwen3-ASR 1.7B (Q8_0)",
        size_label: "2.18 GB",
        description: "日英最高精度・技術用語と英語混じりに強い",
        file_hints: &["qwen3-asr-1.7b", "q8_0"],
        supports_prompt: true,
        supports_keywords: false,
        prefer_cpu: false,
        languages: "ja / en / 多言語",
    },
    ModelCatalogEntry {
        id: "haas-ja-v1.0:q8_0",
        label: "Haas-ASR JA v1.0 (Q8_0)",
        size_label: "0.66 GB",
        description: "日本語特化・Keywords 直接語彙ブースト対応（CPU 0.1s・VRAM 0）",
        file_hints: &["haas-", "q8_0"],
        supports_prompt: false,
        supports_keywords: true,
        prefer_cpu: true,
        languages: "ja",
    },
    ModelCatalogEntry {
        id: "reazonspeech-v2:q8_0",
        label: "ReazonSpeech v2 (Q8_0)",
        size_label: "0.66 GB",
        description: "日本語 FastConformer（ローカル同梱済み）",
        file_hints: &["reazonspeech-nemo", "q8_0"],
        supports_prompt: false,
        supports_keywords: false,
        prefer_cpu: false,
        languages: "ja",
    },
    ModelCatalogEntry {
        id: "cohere-transcribe-2.0:q8_0",
        label: "Cohere Transcribe 2.0 (Q8_0)",
        size_label: "2.29 GB",
        description: "日英多言語・高精度バッチ認識",
        file_hints: &["cohere-transcribe-2.0", "q8_0"],
        supports_prompt: false,
        supports_keywords: false,
        prefer_cpu: false,
        languages: "ja / en / 多言語",
    },
];

pub fn find_catalog_entry(model_id: &str) -> Option<&'static ModelCatalogEntry> {
    MODEL_CATALOG.iter().find(|m| m.id == model_id)
}

#[derive(Debug, Clone)]
pub struct TranscribeOutput {
    pub text: String,
    pub infer_ms: f64,
    pub used_prompt: bool,
    pub used_keywords: bool,
}

fn cuda_runtime_dll_dirs(extra_dir: &Path) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Some(p) = std::env::var_os("CUDA_PATH") {
        let pb = PathBuf::from(p);
        if pb.is_dir() {
            roots.push(pb);
        }
    }
    if let Some(pf) = std::env::var_os("ProgramFiles") {
        let base = PathBuf::from(pf).join("NVIDIA GPU Computing Toolkit").join("CUDA");
        if let Ok(entries) = fs::read_dir(&base) {
            let mut versions: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect();
            versions.sort();
            versions.reverse();
            roots.extend(versions);
        }
    }

    let mut out: Vec<PathBuf> = Vec::new();
    let mut push_if_cuda = |dir: PathBuf| {
        let has_cuda_dll = fs::read_dir(&dir)
            .map(|rd| {
                rd.flatten().any(|e| {
                    let name = e.file_name().to_string_lossy().to_ascii_lowercase();
                    name.starts_with("cudart64_") || name.starts_with("cublas64_")
                })
            })
            .unwrap_or(false);
        if has_cuda_dll && !out.contains(&dir) {
            out.push(dir);
        }
    };
    push_if_cuda(extra_dir.to_path_buf());
    for root in roots {
        push_if_cuda(root.join("bin").join("x64"));
        push_if_cuda(root.join("bin"));
    }
    out
}

fn prepend_path_dirs(dirs: &[PathBuf]) {
    if dirs.is_empty() {
        return;
    }
    let current = std::env::var_os("PATH").unwrap_or_default();
    let mut parts: Vec<std::ffi::OsString> = dirs.iter().map(|d| d.as_os_str().to_os_string()).collect();
    for part in std::env::split_paths(&current) {
        if !dirs.iter().any(|d| d == &part) {
            parts.push(part.into_os_string());
        }
    }
    if let Ok(joined) = std::env::join_paths(parts) {
        std::env::set_var("PATH", joined);
    }
}

fn set_dll_directory(dir: &Path) {
    #[link(name = "kernel32")]
    extern "system" {
        fn SetDllDirectoryW(lp_path_name: *const u16) -> i32;
    }
    let mut wide: Vec<u16> = dir.as_os_str().encode_wide().collect();
    wide.push(0);
    unsafe { SetDllDirectoryW(wide.as_ptr()) };
}

fn probe_speech_devices(dir: &Path) -> Option<String> {
    use std::io::Read;
    let exe = dir.join("speech.exe");
    let mut cmd = Command::new(&exe);
    cmd.arg("devices")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW);
    let mut child = cmd.spawn().ok()?;
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if !status.success() {
                    return None;
                }
                break;
            }
            Ok(None) => {
                if started.elapsed() > Duration::from_secs(8) {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(_) => return None,
        }
    }
    let mut out = String::new();
    if let Some(mut stdout) = child.stdout.take() {
        let _ = stdout.read_to_string(&mut out);
    }
    Some(out)
}

pub fn resolve_speech_runtime(root: &Path) -> RuntimeBackend {
    let models_dir = root.join("models");
    let _ = fs::create_dir_all(&models_dir);
    std::env::set_var("SPEECH_MODEL_DIR", &models_dir);
    std::env::set_var("SPEECH_NO_UPDATE_CHECK", "1");

    let cuda_dir = root.join("runtime").join("speech-cuda");
    static CUDA_READY: OnceLock<bool> = OnceLock::new();
    let is_cuda = *CUDA_READY.get_or_init(|| {
        for name in ["speech.exe", "speech.dll", "ggml.dll", "ggml-base.dll", "ggml-cuda.dll"] {
            if !cuda_dir.join(name).is_file() {
                return false;
            }
        }
        let dirs = cuda_runtime_dll_dirs(&cuda_dir);
        prepend_path_dirs(&dirs);
        if std::env::var_os("GGML_CUDA_CUBLAS_COMPUTE_TYPE").is_none() {
            std::env::set_var("GGML_CUDA_CUBLAS_COMPUTE_TYPE", "bf16");
        }
        if std::env::var_os("GGML_CUDA_MMQ_PREC").is_none() {
            std::env::set_var("GGML_CUDA_MMQ_PREC", "q8");
        }
        match probe_speech_devices(&cuda_dir) {
            Some(text) => text.to_ascii_lowercase().contains("cuda"),
            None => false,
        }
    });

    if is_cuda {
        let compute = std::env::var("GGML_CUDA_CUBLAS_COMPUTE_TYPE").unwrap_or_else(|_| "bf16".to_string());
        RuntimeBackend {
            dir: cuda_dir,
            is_cuda: true,
            flash_attention: true,
            cublas_compute: compute,
        }
    } else {
        RuntimeBackend {
            dir: root.join("runtime").join("speech"),
            is_cuda: false,
            flash_attention: false,
            cublas_compute: "vulkan".to_string(),
        }
    }
}

fn collect_gguf_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_gguf_files(&path, out);
        } else if path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("gguf"))
            .unwrap_or(false)
        {
            out.push(path);
        }
    }
}

pub fn find_vad_file(models_dir: &Path) -> Option<PathBuf> {
    let mut files = Vec::new();
    collect_gguf_files(models_dir, &mut files);
    files.into_iter().find(|p| {
        p.file_name()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase().contains("silero-vad"))
            .unwrap_or(false)
    })
}

pub fn resolve_model_file(
    models_dir: &Path,
    entry: &ModelCatalogEntry,
    cached_paths: &std::collections::BTreeMap<String, String>,
) -> Option<PathBuf> {
    if let Some(p) = cached_paths.get(entry.id) {
        let pb = PathBuf::from(p);
        if pb.is_file() {
            return Some(pb);
        }
    }
    let mut files = Vec::new();
    collect_gguf_files(models_dir, &mut files);
    let primary = entry.file_hints.first()?.to_ascii_lowercase();
    let quant = entry.file_hints.get(1).map(|s| s.to_ascii_lowercase());

    // First pass: match both primary hint and quant hint.
    if let Some(q) = &quant {
        if let Some(p) = files.iter().find(|f| {
            let name = f.file_name().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
            name.contains(&primary) && name.contains(q)
        }) {
            return Some(p.clone());
        }
    }
    // Second pass: match primary hint only.
    files
        .into_iter()
        .find(|f| {
            let name = f.file_name().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
            name.contains(&primary)
        })
}

pub fn pull_model(
    speech_exe: &Path,
    models_dir: &Path,
    model_id: &str,
    mut on_line: impl FnMut(String),
) -> Result<PathBuf, String> {
    fs::create_dir_all(models_dir).map_err(|e| format!("failed to create models dir: {e}"))?;
    let mut child = Command::new(speech_exe)
        .args(["pull", model_id])
        .env("SPEECH_MODEL_DIR", models_dir)
        .env("SPEECH_NO_UPDATE_CHECK", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| format!("failed to spawn speech.exe pull: {e}"))?;

    let stderr = child.stderr.take();
    let stdout = child.stdout.take();

    let (tx, rx) = std::sync::mpsc::channel::<String>();
    let tx_err = tx.clone();
    let err_thread = std::thread::spawn(move || {
        if let Some(err) = stderr {
            let reader = BufReader::new(err);
            for line in reader.lines().map_while(Result::ok) {
                let trimmed = line.trim().to_string();
                if !trimmed.is_empty() {
                    let _ = tx_err.send(trimmed);
                }
            }
        }
    });

    let out_thread = std::thread::spawn(move || {
        let mut last = String::new();
        if let Some(out) = stdout {
            let reader = BufReader::new(out);
            for line in reader.lines().map_while(Result::ok) {
                let trimmed = line.trim().to_string();
                if !trimmed.is_empty() {
                    last = trimmed.clone();
                    let _ = tx.send(trimmed);
                }
            }
        }
        last
    });

    for line in rx {
        on_line(line);
    }

    let status = child.wait().map_err(|e| format!("speech.exe pull wait failed: {e}"))?;
    let _ = err_thread.join();
    let stdout_last = out_thread.join().unwrap_or_default();

    if !status.success() {
        return Err(format!("speech.exe pull {model_id} exited with {status}"));
    }
    let path = PathBuf::from(&stdout_last);
    if path.is_file() {
        Ok(path)
    } else if let Some(entry) = find_catalog_entry(model_id) {
        resolve_model_file(models_dir, entry, &std::collections::BTreeMap::new())
            .ok_or_else(|| format!("pulled model not found on disk: {stdout_last}"))
    } else {
        Err(format!("pulled model path invalid: {stdout_last}"))
    }
}

type FnVersion = unsafe extern "C" fn() -> *const c_char;
type FnLastError = unsafe extern "C" fn() -> *const c_char;
type FnDeviceCount = unsafe extern "C" fn() -> usize;
type FnDeviceName = unsafe extern "C" fn(usize) -> *const c_char;
type FnDeviceKind = unsafe extern "C" fn(usize, *mut c_int) -> c_int;
type FnDeviceMemory = unsafe extern "C" fn(usize, *mut u64, *mut u64) -> c_int;
type FnOptionFromName = unsafe extern "C" fn(*const c_char, *mut c_int) -> c_int;
type FnLoadParamsNew = unsafe extern "C" fn(*mut *mut c_void) -> c_int;
type FnLoadParamsFree = unsafe extern "C" fn(*mut c_void);
type FnLoadParamsSet = unsafe extern "C" fn(*mut c_void, *const c_char) -> c_int;
type FnLoadParamsSetWarmup = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
type FnModelLoad = unsafe extern "C" fn(*const c_char, *mut c_void, *mut *mut c_void) -> c_int;
type FnModelFree = unsafe extern "C" fn(*mut c_void);
type FnModelGetInfo = unsafe extern "C" fn(*mut c_void, *mut *mut c_void) -> c_int;
type FnModelInfoFree = unsafe extern "C" fn(*mut c_void);
type FnModelInfoStr = unsafe extern "C" fn(*mut c_void) -> *const c_char;
type FnModelInfoI32 = unsafe extern "C" fn(*mut c_void) -> c_int;
type FnModelInfoTakes = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
type FnModelInfoChoiceCount = unsafe extern "C" fn(*mut c_void, c_int) -> usize;
type FnModelInfoChoice = unsafe extern "C" fn(*mut c_void, c_int, usize) -> *const c_char;
type FnRequestNew = unsafe extern "C" fn(*mut c_void, *mut *mut c_void) -> c_int;
type FnRequestFree = unsafe extern "C" fn(*mut c_void);
type FnRequestSetAudio = unsafe extern "C" fn(*mut c_void, *const f32, usize, c_int) -> c_int;
type FnRequestSetString = unsafe extern "C" fn(*mut c_void, c_int, *const c_char) -> c_int;
type FnRequestSetInt = unsafe extern "C" fn(*mut c_void, c_int, i64) -> c_int;
type FnRequestSetFloat = unsafe extern "C" fn(*mut c_void, c_int, f64) -> c_int;
type FnRequestSetBool = unsafe extern "C" fn(*mut c_void, c_int, c_int) -> c_int;
type FnTranscribe = unsafe extern "C" fn(*mut c_void) -> c_int;
type FnDetect = unsafe extern "C" fn(*mut c_void) -> c_int;
type FnRequestResult = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
type FnResultText = unsafe extern "C" fn(*mut c_void) -> *const c_char;
type FnResultSegmentCount = unsafe extern "C" fn(*mut c_void) -> usize;
type FnResultSegment = unsafe extern "C" fn(*mut c_void, usize, *mut f64, *mut f64, *mut *const c_char) -> c_int;

struct Api {
    version: FnVersion,
    last_error: FnLastError,
    last_error_option: FnLastError,
    device_count: FnDeviceCount,
    device_name: FnDeviceName,
    device_description: FnDeviceName,
    device_kind: FnDeviceKind,
    device_memory: FnDeviceMemory,
    option_from_name: FnOptionFromName,
    load_params_new: FnLoadParamsNew,
    load_params_free: FnLoadParamsFree,
    load_params_set_device: FnLoadParamsSet,
    load_params_set_warmup: FnLoadParamsSetWarmup,
    model_load: FnModelLoad,
    model_free: FnModelFree,
    model_get_info: FnModelGetInfo,
    model_info_free: FnModelInfoFree,
    model_info_device: FnModelInfoStr,
    model_info_sample_rate: FnModelInfoI32,
    model_info_takes: FnModelInfoTakes,
    model_info_choice_count: FnModelInfoChoiceCount,
    model_info_choice: FnModelInfoChoice,
    request_new: FnRequestNew,
    request_free: FnRequestFree,
    request_set_audio: FnRequestSetAudio,
    request_set_string: FnRequestSetString,
    request_set_int: FnRequestSetInt,
    request_set_float: FnRequestSetFloat,
    request_set_bool: FnRequestSetBool,
    transcribe: FnTranscribe,
    detect: FnDetect,
    request_result: FnRequestResult,
    result_text: FnResultText,
    result_segment_count: FnResultSegmentCount,
    result_segment: FnResultSegment,
}

struct LoadedAsrModel {
    id: String,
    path: PathBuf,
    handle: *mut c_void,
    actual_device: String,
    sample_rate: i32,
    takes_language: bool,
    takes_prompt: bool,
    takes_keywords: bool,
    takes_keywords_alpha: bool,
    takes_keywords_guard: bool,
    language_choices: Vec<String>,
}

pub struct SpeechAsrEngine {
    _library: Library,
    api: Api,
    option_cache: RefCell<HashMap<String, i32>>,
    pub backend: RuntimeBackend,
    pub library_version: String,
    pub devices: Vec<DeviceInfo>,
    vad_handle: Option<*mut c_void>,
    loaded: Option<LoadedAsrModel>,
}

// Engine is owned by a single background worker thread or protected by Mutex.
unsafe impl Send for SpeechAsrEngine {}

impl SpeechAsrEngine {
    pub fn new(root: &Path) -> Result<Self, String> {
        let backend = resolve_speech_runtime(root);
        let dir = backend
            .dir
            .canonicalize()
            .map_err(|e| format!("speech runtime dir not found ({}): {e}", backend.dir.display()))?;
        let dll_path = dir.join("speech.dll");
        if !dll_path.is_file() {
            return Err(format!("speech.dll not found: {}", dll_path.display()));
        }
        set_dll_directory(&dir);
        let library = unsafe { Library::new(&dll_path) }
            .map_err(|e| format!("failed to load speech.dll: {e}"))?;

        macro_rules! sym {
            ($name:literal, $ty:ty) => {{
                let s: libloading::Symbol<$ty> = unsafe { library.get(concat!($name, "\0").as_bytes()) }
                    .map_err(|e| format!("missing symbol {}: {e}", $name))?;
                *s
            }};
        }

        let api = Api {
            version: sym!("speech_version", FnVersion),
            last_error: sym!("speech_last_error", FnLastError),
            last_error_option: sym!("speech_last_error_option", FnLastError),
            device_count: sym!("speech_device_count", FnDeviceCount),
            device_name: sym!("speech_device_name", FnDeviceName),
            device_description: sym!("speech_device_description", FnDeviceName),
            device_kind: sym!("speech_device_get_kind", FnDeviceKind),
            device_memory: sym!("speech_device_memory", FnDeviceMemory),
            option_from_name: sym!("speech_option_from_name", FnOptionFromName),
            load_params_new: sym!("speech_load_params_new", FnLoadParamsNew),
            load_params_free: sym!("speech_load_params_free", FnLoadParamsFree),
            load_params_set_device: sym!("speech_load_params_set_device", FnLoadParamsSet),
            load_params_set_warmup: sym!("speech_load_params_set_warmup", FnLoadParamsSetWarmup),
            model_load: sym!("speech_model_load", FnModelLoad),
            model_free: sym!("speech_model_free", FnModelFree),
            model_get_info: sym!("speech_model_get_info", FnModelGetInfo),
            model_info_free: sym!("speech_model_info_free", FnModelInfoFree),
            model_info_device: sym!("speech_model_info_device", FnModelInfoStr),
            model_info_sample_rate: sym!("speech_model_info_sample_rate", FnModelInfoI32),
            model_info_takes: sym!("speech_model_info_takes", FnModelInfoTakes),
            model_info_choice_count: sym!("speech_model_info_option_choice_count", FnModelInfoChoiceCount),
            model_info_choice: sym!("speech_model_info_option_choice", FnModelInfoChoice),
            request_new: sym!("speech_request_new", FnRequestNew),
            request_free: sym!("speech_request_free", FnRequestFree),
            request_set_audio: sym!("speech_request_set_audio", FnRequestSetAudio),
            request_set_string: sym!("speech_request_set_string", FnRequestSetString),
            request_set_int: sym!("speech_request_set_int", FnRequestSetInt),
            request_set_float: sym!("speech_request_set_float", FnRequestSetFloat),
            request_set_bool: sym!("speech_request_set_bool", FnRequestSetBool),
            transcribe: sym!("speech_transcribe", FnTranscribe),
            detect: sym!("speech_detect", FnDetect),
            request_result: sym!("speech_request_result", FnRequestResult),
            result_text: sym!("speech_result_text", FnResultText),
            result_segment_count: sym!("speech_result_segment_count", FnResultSegmentCount),
            result_segment: sym!("speech_result_segment", FnResultSegment),
        };

        let version = Self::decode_c(unsafe { (api.version)() });
        let devices = Self::enumerate_devices(&api);

        let mut engine = Self {
            _library: library,
            api,
            option_cache: RefCell::new(HashMap::new()),
            backend,
            library_version: version,
            devices,
            vad_handle: None,
            loaded: None,
        };
        engine.try_load_vad(&root.join("models"));
        Ok(engine)
    }

    fn try_load_vad(&mut self, models_dir: &Path) {
        let mut files = Vec::new();
        collect_gguf_files(models_dir, &mut files);
        let Some(vad_path) = files.into_iter().find(|p| {
            p.file_name()
                .and_then(|s| s.to_str())
                .map(|s| s.to_ascii_lowercase().contains("silero-vad"))
                .unwrap_or(false)
        }) else {
            return;
        };

        let mut params: *mut c_void = std::ptr::null_mut();
        if unsafe { (self.api.load_params_new)(&mut params) } != SPEECH_OK || params.is_null() {
            return;
        }
        let ok_setup = (|| -> Option<*mut c_void> {
            let c_dev = CString::new("cpu").ok()?;
            if unsafe { (self.api.load_params_set_device)(params, c_dev.as_ptr()) } != SPEECH_OK {
                return None;
            }
            let _ = unsafe { (self.api.load_params_set_warmup)(params, 1) };
            let path_s = vad_path.to_string_lossy();
            let c_path = CString::new(path_s.as_ref()).ok()?;
            let mut handle: *mut c_void = std::ptr::null_mut();
            if unsafe { (self.api.model_load)(c_path.as_ptr(), params, &mut handle) } == SPEECH_OK
                && !handle.is_null()
            {
                Some(handle)
            } else {
                None
            }
        })();
        unsafe { (self.api.load_params_free)(params) };
        self.vad_handle = ok_setup;
    }

    pub fn has_vad(&self) -> bool {
        self.vad_handle.is_some()
    }

    pub fn detect_speech_regions(
        &self,
        samples: &[f32],
        sample_rate: i32,
        threshold: f64,
        speech_pad_ms: i64,
    ) -> Result<Vec<(f64, f64)>, String> {
        let vad = self
            .vad_handle
            .ok_or_else(|| "Silero VAD model is not loaded".to_string())?;
        if samples.is_empty() {
            return Ok(Vec::new());
        }

        let mut req: *mut c_void = std::ptr::null_mut();
        self.check(unsafe { (self.api.request_new)(vad, &mut req) }, "vad request_new")?;

        let result = (|| -> Result<Vec<(f64, f64)>, String> {
            self.check(
                unsafe { (self.api.request_set_audio)(req, samples.as_ptr(), samples.len(), sample_rate) },
                "vad request_set_audio",
            )?;
            if let Some(id) = self.option_id("threshold") {
                let _ = unsafe { (self.api.request_set_float)(req, id, threshold.clamp(0.05, 0.95)) };
            }
            if let Some(id) = self.option_id("min_speech_duration_ms") {
                let _ = unsafe { (self.api.request_set_int)(req, id, 150) };
            }
            if let Some(id) = self.option_id("min_silence_duration_ms") {
                let _ = unsafe { (self.api.request_set_int)(req, id, 200) };
            }
            if let Some(id) = self.option_id("speech_pad_ms") {
                let _ = unsafe { (self.api.request_set_int)(req, id, speech_pad_ms.max(0)) };
            }
            self.check(unsafe { (self.api.detect)(req) }, "speech_detect")?;

            let res_ptr = unsafe { (self.api.request_result)(req) };
            if res_ptr.is_null() {
                return Ok(Vec::new());
            }
            let count = unsafe { (self.api.result_segment_count)(res_ptr) };
            let mut regions = Vec::with_capacity(count);
            for i in 0..count {
                let mut start = 0.0f64;
                let mut end = 0.0f64;
                let mut text_ptr: *const c_char = std::ptr::null();
                if unsafe { (self.api.result_segment)(res_ptr, i, &mut start, &mut end, &mut text_ptr) }
                    == SPEECH_OK
                    && end > start
                {
                    regions.push((start, end));
                }
            }
            Ok(regions)
        })();

        unsafe { (self.api.request_free)(req) };
        result
    }

    pub fn filter_audio_with_vad(
        &self,
        samples: &[f32],
        sample_rate: i32,
        threshold: f64,
        speech_pad_ms: i64,
    ) -> Result<(Vec<f32>, usize), String> {
        let regions = self.detect_speech_regions(samples, sample_rate, threshold, speech_pad_ms)?;
        if regions.is_empty() {
            return Ok((Vec::new(), 0));
        }
        let sr = sample_rate.max(1) as f64;
        let gap_len = (sample_rate.max(1) as usize * 8) / 100; // 80ms gap
        let mut out = Vec::new();
        let mut kept = 0usize;
        for (start_s, end_s) in &regions {
            let s = ((*start_s * sr).floor() as isize).clamp(0, samples.len() as isize) as usize;
            let e = ((*end_s * sr).ceil() as isize).clamp(0, samples.len() as isize) as usize;
            if e <= s {
                continue;
            }
            if kept > 0 && gap_len > 0 {
                out.resize(out.len() + gap_len, 0.0);
            }
            out.extend_from_slice(&samples[s..e]);
            kept += 1;
        }
        Ok((out, kept))
    }

    fn decode_c(raw: *const c_char) -> String {
        if raw.is_null() {
            return String::new();
        }
        unsafe { CStr::from_ptr(raw) }.to_string_lossy().into_owned()
    }

    fn enumerate_devices(api: &Api) -> Vec<DeviceInfo> {
        let count = unsafe { (api.device_count)() };
        let mut out = Vec::new();
        for i in 0..count {
            let name = Self::decode_c(unsafe { (api.device_name)(i) });
            let description = Self::decode_c(unsafe { (api.device_description)(i) }).trim().to_string();
            let mut kind = 0 as c_int;
            unsafe { (api.device_kind)(i, &mut kind) };
            let kind_str = match kind {
                SPEECH_DEVICE_CPU => "cpu",
                SPEECH_DEVICE_GPU => "gpu",
                SPEECH_DEVICE_IGPU => "igpu",
                _ => "unknown",
            };
            let mut total = 0u64;
            let mut free = 0u64;
            unsafe { (api.device_memory)(i, &mut total, &mut free) };
            out.push(DeviceInfo {
                name,
                description,
                kind: kind_str.to_string(),
                total_bytes: total,
                free_bytes: free,
            });
        }
        out
    }

    fn check(&self, status: c_int, ctx: &str) -> Result<(), String> {
        if status == SPEECH_OK {
            return Ok(());
        }
        let msg = Self::decode_c(unsafe { (self.api.last_error)() });
        let opt = Self::decode_c(unsafe { (self.api.last_error_option)() });
        if opt.is_empty() {
            Err(format!("{ctx}: {msg} (code={status})"))
        } else {
            Err(format!("{ctx}: {msg} (option={opt}, code={status})"))
        }
    }

    fn option_id(&self, name: &str) -> Option<i32> {
        if let Some(&id) = self.option_cache.borrow().get(name) {
            return Some(id);
        }
        let c_name = CString::new(name).ok()?;
        let mut id = 0 as c_int;
        let status = unsafe { (self.api.option_from_name)(c_name.as_ptr(), &mut id) };
        if status == SPEECH_OK {
            self.option_cache.borrow_mut().insert(name.to_string(), id);
            Some(id)
        } else {
            None
        }
    }

    pub fn resolve_device(&self, requested: &str) -> String {
        let req = requested.trim();
        let low = req.to_ascii_lowercase();
        if low == "cpu" {
            return "cpu".to_string();
        }
        if low == "auto" || low == "gpu" {
            if let Some(d) = self.devices.iter().filter(|d| d.kind == "gpu").max_by_key(|d| d.total_bytes) {
                return d.name.clone();
            }
            if let Some(d) = self.devices.iter().filter(|d| d.kind == "igpu").max_by_key(|d| d.total_bytes) {
                return d.name.clone();
            }
            return "cpu".to_string();
        }
        if let Some(d) = self.devices.iter().find(|d| d.name.eq_ignore_ascii_case(req)) {
            return d.name.clone();
        }
        self.resolve_device("auto")
    }

    pub fn is_loaded(&self) -> bool {
        self.loaded.is_some()
    }

    #[allow(dead_code)]
    pub fn loaded_model_id(&self) -> Option<&str> {
        self.loaded.as_ref().map(|m| m.id.as_str())
    }

    #[allow(dead_code)]
    pub fn loaded_device(&self) -> Option<&str> {
        self.loaded.as_ref().map(|m| m.actual_device.as_str())
    }

    pub fn unload_model(&mut self) {
        if let Some(m) = self.loaded.take() {
            if !m.handle.is_null() {
                unsafe { (self.api.model_free)(m.handle) };
            }
        }
    }

    pub fn load_model(&mut self, model_id: &str, model_path: &Path, requested_device: &str) -> Result<String, String> {
        if let Some(cur) = &self.loaded {
            if cur.id == model_id && cur.path == model_path {
                return Ok(cur.actual_device.clone());
            }
        }
        self.unload_model();

        let dev = if requested_device.trim().eq_ignore_ascii_case("auto")
            && find_catalog_entry(model_id).map(|m| m.prefer_cpu).unwrap_or(false)
        {
            "cpu".to_string()
        } else {
            self.resolve_device(requested_device)
        };
        let mut params: *mut c_void = std::ptr::null_mut();
        self.check(unsafe { (self.api.load_params_new)(&mut params) }, "load_params_new")?;

        let result = (|| -> Result<LoadedAsrModel, String> {
            let c_dev = CString::new(dev.as_str()).map_err(|e| e.to_string())?;
            self.check(unsafe { (self.api.load_params_set_device)(params, c_dev.as_ptr()) }, "set_device")?;
            self.check(unsafe { (self.api.load_params_set_warmup)(params, 1) }, "set_warmup")?;

            let path_s = model_path.to_string_lossy();
            let c_path = CString::new(path_s.as_ref()).map_err(|e| e.to_string())?;
            let mut handle: *mut c_void = std::ptr::null_mut();
            self.check(
                unsafe { (self.api.model_load)(c_path.as_ptr(), params, &mut handle) },
                "model_load",
            )?;
            if handle.is_null() {
                return Err("speech_model_load returned null handle".to_string());
            }

            let mut info: *mut c_void = std::ptr::null_mut();
            let info_rc = unsafe { (self.api.model_get_info)(handle, &mut info) };
            let (mut actual_device, mut sr) = (dev.clone(), 16_000);
            let (mut takes_lang, mut takes_prompt, mut takes_kw, mut takes_kwa, mut takes_kwg) =
                (false, false, false, false, false);
            let mut lang_choices = Vec::new();

            if info_rc == SPEECH_OK && !info.is_null() {
                let d = Self::decode_c(unsafe { (self.api.model_info_device)(info) });
                if !d.is_empty() {
                    actual_device = d;
                }
                let s = unsafe { (self.api.model_info_sample_rate)(info) };
                if s > 0 {
                    sr = s;
                }
                if let Some(id) = self.option_id("language") {
                    takes_lang = unsafe { (self.api.model_info_takes)(info, id) != 0 };
                    if takes_lang {
                        let count = unsafe { (self.api.model_info_choice_count)(info, id) };
                        for i in 0..count {
                            let c = Self::decode_c(unsafe { (self.api.model_info_choice)(info, id, i) });
                            if !c.is_empty() {
                                lang_choices.push(c);
                            }
                        }
                    }
                }
                if let Some(id) = self.option_id("prompt") {
                    takes_prompt = unsafe { (self.api.model_info_takes)(info, id) != 0 };
                }
                if let Some(id) = self.option_id("keywords") {
                    takes_kw = unsafe { (self.api.model_info_takes)(info, id) != 0 };
                }
                if let Some(id) = self.option_id("keywords_alpha") {
                    takes_kwa = unsafe { (self.api.model_info_takes)(info, id) != 0 };
                }
                if let Some(id) = self.option_id("keywords_guard") {
                    takes_kwg = unsafe { (self.api.model_info_takes)(info, id) != 0 };
                }
                unsafe { (self.api.model_info_free)(info) };
            }

            Ok(LoadedAsrModel {
                id: model_id.to_string(),
                path: model_path.to_path_buf(),
                handle,
                actual_device,
                sample_rate: sr,
                takes_language: takes_lang,
                takes_prompt,
                takes_keywords: takes_kw,
                takes_keywords_alpha: takes_kwa,
                takes_keywords_guard: takes_kwg,
                language_choices: lang_choices,
            })
        })();

        unsafe { (self.api.load_params_free)(params) };
        let loaded = result?;
        let active_dev = loaded.actual_device.clone();
        self.loaded = Some(loaded);
        Ok(active_dev)
    }

    fn resolve_language_value(requested: &str, choices: &[String]) -> Option<String> {
        let req = requested.trim();
        if req.is_empty() || req.eq_ignore_ascii_case("auto") {
            return None;
        }
        if choices.is_empty() {
            return Some(req.to_string());
        }
        let low = req.to_ascii_lowercase();
        if let Some(exact) = choices.iter().find(|c| c.eq_ignore_ascii_case(&low)) {
            return Some(exact.clone());
        }
        let alt = match low.as_str() {
            "ja" => "japanese",
            "en" => "english",
            _ => "",
        };
        if !alt.is_empty() {
            if let Some(m) = choices.iter().find(|c| c.eq_ignore_ascii_case(alt)) {
                return Some(m.clone());
            }
        }
        None
    }

    pub fn transcribe(
        &mut self,
        samples: &[f32],
        sample_rate: i32,
        language: &str,
        prompt: &str,
        keywords: &str,
        keywords_alpha: f64,
        keywords_guard: bool,
    ) -> Result<TranscribeOutput, String> {
        if samples.is_empty() {
            return Ok(TranscribeOutput {
                text: String::new(),
                infer_ms: 0.0,
                used_prompt: false,
                used_keywords: false,
            });
        }
        let model = self
            .loaded
            .as_ref()
            .ok_or_else(|| "ASR model is not loaded".to_string())?;

        let mut req: *mut c_void = std::ptr::null_mut();
        self.check(unsafe { (self.api.request_new)(model.handle, &mut req) }, "request_new")?;

        let outcome = (|| -> Result<TranscribeOutput, String> {
            let sr = if sample_rate > 0 { sample_rate } else { model.sample_rate };
            self.check(
                unsafe { (self.api.request_set_audio)(req, samples.as_ptr(), samples.len(), sr) },
                "request_set_audio",
            )?;

            if model.takes_language {
                if let (Some(opt_id), Some(val)) = (
                    self.option_id("language"),
                    Self::resolve_language_value(language, &model.language_choices),
                ) {
                    if let Ok(c_val) = CString::new(val) {
                        let _ = unsafe { (self.api.request_set_string)(req, opt_id, c_val.as_ptr()) };
                    }
                }
            }

            let mut used_prompt = false;
            if model.takes_prompt && !prompt.trim().is_empty() {
                if let (Some(opt_id), Ok(c_val)) = (self.option_id("prompt"), CString::new(prompt.trim())) {
                    if unsafe { (self.api.request_set_string)(req, opt_id, c_val.as_ptr()) } == SPEECH_OK {
                        used_prompt = true;
                    }
                }
            }

            let mut used_keywords = false;
            if model.takes_keywords && !keywords.trim().is_empty() {
                if let (Some(opt_id), Ok(c_val)) = (self.option_id("keywords"), CString::new(keywords.trim())) {
                    if unsafe { (self.api.request_set_string)(req, opt_id, c_val.as_ptr()) } == SPEECH_OK {
                        used_keywords = true;
                        if model.takes_keywords_alpha {
                            if let Some(a_id) = self.option_id("keywords_alpha") {
                                let _ = unsafe { (self.api.request_set_float)(req, a_id, keywords_alpha) };
                            }
                        }
                        if model.takes_keywords_guard {
                            if let Some(g_id) = self.option_id("keywords_guard") {
                                let _ = unsafe {
                                    (self.api.request_set_bool)(req, g_id, if keywords_guard { 1 } else { 0 })
                                };
                            }
                        }
                    }
                }
            }

            // Ensure timestamps are off (incompatible with keywords on Haas-ASR).
            if let Some(ts_id) = self.option_id("timestamps") {
                let _ = unsafe { (self.api.request_set_bool)(req, ts_id, 0) };
            }

            let t0 = Instant::now();
            self.check(unsafe { (self.api.transcribe)(req) }, "speech_transcribe")?;
            let infer_ms = t0.elapsed().as_secs_f64() * 1000.0;

            let res_ptr = unsafe { (self.api.request_result)(req) };
            let text = if res_ptr.is_null() {
                String::new()
            } else {
                Self::decode_c(unsafe { (self.api.result_text)(res_ptr) }).trim().to_string()
            };

            Ok(TranscribeOutput {
                text,
                infer_ms,
                used_prompt,
                used_keywords,
            })
        })();

        unsafe { (self.api.request_free)(req) };
        outcome
    }

    pub fn loaded_capabilities(&self) -> (bool, bool, bool) {
        match &self.loaded {
            Some(m) => (m.takes_language, m.takes_prompt, m.takes_keywords),
            None => (false, false, false),
        }
    }
}

impl Drop for SpeechAsrEngine {
    fn drop(&mut self) {
        self.unload_model();
        if let Some(vad) = self.vad_handle.take() {
            if !vad.is_null() {
                unsafe { (self.api.model_free)(vad) };
            }
        }
    }
}
