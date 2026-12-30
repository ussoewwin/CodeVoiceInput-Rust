#![allow(clippy::upper_case_acronyms)]

use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::ptr;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const ERROR_ALREADY_EXISTS: u32 = 183;
const CF_UNICODETEXT: u32 = 13;
const GMEM_MOVEABLE: u32 = 0x0002;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const SW_RESTORE: i32 = 9;

const WH_KEYBOARD_LL: i32 = 13;
const WM_KEYDOWN: usize = 0x0100;
const WM_KEYUP: usize = 0x0101;
const WM_SYSKEYDOWN: usize = 0x0104;
const WM_SYSKEYUP: usize = 0x0105;
const WM_QUIT: u32 = 0x0012;
const WM_TIMER: u32 = 0x0113;
const WM_APP_ARM_CTRL: u32 = 0x8003;
const LLKHF_INJECTED: u32 = 0x10;
const LLKHF_ALTDOWN: u32 = 0x20;

const INPUT_KEYBOARD: u32 = 1;
const KEYEVENTF_KEYUP: u32 = 0x0002;
const MAPVK_VK_TO_VSC: u32 = 0;

const VK_SHIFT: i32 = 0x10;
const VK_CONTROL: i32 = 0x11;
const VK_MENU: i32 = 0x12;
const VK_SPACE: u32 = 0x20;
const VK_V: u16 = 0x56;
const VK_F9: u32 = 0x78;
const VK_LWIN: i32 = 0x5B;
const VK_RWIN: i32 = 0x5C;
const VK_LSHIFT: i32 = 0xA0;
const VK_RSHIFT: i32 = 0xA1;
const VK_LCONTROL: i32 = 0xA2;
const VK_RCONTROL: u32 = 0xA3;
const VK_LMENU: i32 = 0xA4;
const VK_RMENU: i32 = 0xA5;

const MODIFIER_VKS: &[i32] = &[
    VK_LCONTROL,
    VK_RCONTROL as i32,
    VK_LSHIFT,
    VK_RSHIFT,
    VK_LMENU,
    VK_RMENU,
    VK_LWIN,
    VK_RWIN,
];

#[repr(C)]
#[derive(Clone, Copy)]
struct MOUSEINPUT {
    dx: i32,
    dy: i32,
    mouse_data: u32,
    dw_flags: u32,
    time: u32,
    dw_extra_info: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct KEYBDINPUT {
    w_vk: u16,
    w_scan: u16,
    dw_flags: u32,
    time: u32,
    dw_extra_info: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct HARDWAREINPUT {
    u_msg: u32,
    w_param_l: u16,
    w_param_h: u16,
}

#[repr(C)]
#[derive(Clone, Copy)]
union InputUnion {
    mi: MOUSEINPUT,
    ki: KEYBDINPUT,
    hi: HARDWAREINPUT,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct INPUT {
    r#type: u32,
    u: InputUnion,
}

#[repr(C)]
struct KBDLLHOOKSTRUCT {
    vk_code: u32,
    scan_code: u32,
    flags: u32,
    time: u32,
    dw_extra_info: usize,
}

#[repr(C)]
struct POINT {
    x: i32,
    y: i32,
}

#[repr(C)]
struct MSG {
    hwnd: *mut c_void,
    message: u32,
    w_param: usize,
    l_param: isize,
    time: u32,
    pt: POINT,
}

#[repr(C)]
struct SYSTEMTIME {
    w_year: u16,
    w_month: u16,
    w_day_of_week: u16,
    w_day: u16,
    w_hour: u16,
    w_minute: u16,
    w_second: u16,
    w_milliseconds: u16,
}

type HookProc = unsafe extern "system" fn(i32, usize, isize) -> isize;

#[link(name = "kernel32")]
extern "system" {
    fn CreateMutexW(lp_mutex_attributes: *mut c_void, b_initial_owner: i32, lp_name: *const u16) -> *mut c_void;
    fn CloseHandle(h_object: *mut c_void) -> i32;
    fn GetLastError() -> u32;
    fn GetCurrentThreadId() -> u32;
    fn GetCurrentProcessId() -> u32;
    fn GetCurrentProcess() -> *mut c_void;
    fn GlobalAlloc(u_flags: u32, dw_bytes: usize) -> *mut c_void;
    fn GlobalLock(h_mem: *mut c_void) -> *mut c_void;
    fn GlobalUnlock(h_mem: *mut c_void) -> i32;
    fn GlobalFree(h_mem: *mut c_void) -> *mut c_void;
    fn Beep(dw_freq: u32, dw_duration: u32) -> i32;
    fn GetLocalTime(lp_system_time: *mut SYSTEMTIME);
}

#[link(name = "user32")]
extern "system" {
    fn SetWindowsHookExW(id_hook: i32, lpfn: HookProc, hmod: *mut c_void, dw_thread_id: u32) -> *mut c_void;
    fn CallNextHookEx(hhk: *mut c_void, n_code: i32, w_param: usize, l_param: isize) -> isize;
    fn UnhookWindowsHookEx(hhk: *mut c_void) -> i32;
    fn GetMessageW(lp_msg: *mut MSG, hwnd: *mut c_void, w_msg_filter_min: u32, w_msg_filter_max: u32) -> i32;
    fn TranslateMessage(lp_msg: *const MSG) -> i32;
    fn DispatchMessageW(lp_msg: *const MSG) -> isize;
    fn PostThreadMessageW(id_thread: u32, msg: u32, w_param: usize, l_param: isize) -> i32;
    fn SetTimer(hwnd: *mut c_void, n_id_event: usize, u_elapse: u32, lp_timer_func: *mut c_void) -> usize;
    fn KillTimer(hwnd: *mut c_void, u_id_event: usize) -> i32;
    fn GetAsyncKeyState(v_key: i32) -> i16;
    fn SendInput(c_inputs: u32, p_inputs: *const INPUT, cb_size: i32) -> u32;
    fn MapVirtualKeyW(u_code: u32, u_map_type: u32) -> u32;
    fn OpenClipboard(hwnd_new_owner: *mut c_void) -> i32;
    fn EmptyClipboard() -> i32;
    fn IsClipboardFormatAvailable(format: u32) -> i32;
    fn GetClipboardData(u_format: u32) -> *mut c_void;
    fn SetClipboardData(u_format: u32, h_mem: *mut c_void) -> *mut c_void;
    fn CloseClipboard() -> i32;
    fn GetForegroundWindow() -> *mut c_void;
    fn GetWindowThreadProcessId(hwnd: *mut c_void, lpdw_process_id: *mut u32) -> u32;
    fn IsWindow(hwnd: *mut c_void) -> i32;
    fn IsIconic(hwnd: *mut c_void) -> i32;
    fn ShowWindow(hwnd: *mut c_void, n_cmd_show: i32) -> i32;
    fn SetForegroundWindow(hwnd: *mut c_void) -> i32;
    fn BringWindowToTop(hwnd: *mut c_void) -> i32;
    fn AttachThreadInput(id_attach: u32, id_attach_to: u32, f_attach: i32) -> i32;
    fn GetWindowTextW(hwnd: *mut c_void, lp_string: *mut u16, n_max_count: i32) -> i32;
    fn GetWindowTextLengthW(hwnd: *mut c_void) -> i32;
    fn EnumWindows(lp_enum_func: unsafe extern "system" fn(*mut c_void, isize) -> i32, l_param: isize) -> i32;
    fn GetWindowLongW(hwnd: *mut c_void, n_index: i32) -> i32;
    fn PostMessageW(hwnd: *mut c_void, msg: u32, w_param: usize, l_param: isize) -> i32;
}

const GWL_STYLE: i32 = -16;
const WS_CAPTION: i32 = 0x00C0_0000;
const WM_CLOSE: u32 = 0x0010;

unsafe extern "system" fn enum_self_main_proc(hwnd: *mut c_void, l_param: isize) -> i32 {
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, &mut pid);
    if pid != GetCurrentProcessId() {
        return 1;
    }
    let style = GetWindowLongW(hwnd, GWL_STYLE);
    if (style & WS_CAPTION) != WS_CAPTION {
        return 1;
    }
    let title = window_title(hwnd as usize);
    if title.contains("CodeVoiceInput") && title != "CodeVoiceInputTray" {
        let out = &mut *(l_param as *mut usize);
        *out = hwnd as usize;
        return 0;
    }
    1
}

/// Find the process's main `eframe`/`winit` top-level window HWND (works even when hidden or minimized).
pub fn find_self_main_hwnd() -> Option<usize> {
    let mut found: usize = 0;
    unsafe {
        EnumWindows(enum_self_main_proc, (&mut found as *mut usize) as isize);
    }
    if found != 0 {
        Some(found)
    } else {
        None
    }
}

/// Post `WM_CLOSE` to a window handle (wakes hidden/minimized windows cleanly).
pub fn post_close_window(hwnd: usize) {
    if hwnd != 0 {
        unsafe { PostMessageW(hwnd as *mut c_void, WM_CLOSE, 0, 0) };
    }
}

#[link(name = "advapi32")]
extern "system" {
    fn OpenProcessToken(process_handle: *mut c_void, desired_access: u32, token_handle: *mut *mut c_void) -> i32;
    fn GetTokenInformation(
        token_handle: *mut c_void,
        token_information_class: u32,
        token_information: *mut c_void,
        token_information_length: u32,
        return_length: *mut u32,
    ) -> i32;
}

const TOKEN_QUERY: u32 = 0x0008;
const TOKEN_ELEVATION_CLASS: u32 = 20;

#[repr(C)]
struct TokenElevation {
    token_is_elevated: u32,
}

/// Returns `true` when the current process runs with an elevated (Administrator) token.
pub fn is_process_elevated() -> bool {
    unsafe {
        let mut token: *mut c_void = ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 || token.is_null() {
            return false;
        }
        let mut elev = TokenElevation { token_is_elevated: 0 };
        let mut ret_len: u32 = 0;
        let ok = GetTokenInformation(
            token,
            TOKEN_ELEVATION_CLASS,
            (&mut elev as *mut TokenElevation) as *mut c_void,
            std::mem::size_of::<TokenElevation>() as u32,
            &mut ret_len,
        );
        CloseHandle(token);
        ok != 0 && elev.token_is_elevated != 0
    }
}

#[link(name = "shell32")]
extern "system" {
    fn ShellExecuteW(
        hwnd: *mut c_void,
        lp_operation: *const u16,
        lp_file: *const u16,
        lp_parameters: *const u16,
        lp_directory: *const u16,
        n_show_cmd: i32,
    ) -> isize;
}

const SW_SHOWNORMAL: i32 = 1;

/// Launch an executable elevated via Windows UAC (`runas`).
pub fn launch_elevated_exe(exe_path: &Path, work_dir: &Path) -> Result<(), String> {
    let op: Vec<u16> = "runas\0".encode_utf16().collect();
    let file = wide_null(exe_path);
    let dir = wide_null(work_dir);
    let ret = unsafe {
        ShellExecuteW(
            ptr::null_mut(),
            op.as_ptr(),
            file.as_ptr(),
            ptr::null(),
            dir.as_ptr(),
            SW_SHOWNORMAL,
        )
    };
    if ret <= 32 {
        Err(format!("ShellExecuteW(runas) failed (code={ret})"))
    } else {
        Ok(())
    }
}

pub fn input_struct_size() -> usize {
    std::mem::size_of::<INPUT>()
}

pub fn hotkey_label(key: &str) -> &'static str {
    match key.trim().to_ascii_lowercase().as_str() {
        "lctrl" => "Left Ctrl",
        "ctrl+shift+space" => "Ctrl+Shift+Space",
        "rctrl" => "Right Ctrl",
        "alt+space" => "Alt+Space",
        "f9" => "F9",
        _ => "Left Ctrl",
    }
}

pub fn local_timestamp() -> String {
    let mut st = SYSTEMTIME {
        w_year: 0,
        w_month: 0,
        w_day_of_week: 0,
        w_day: 0,
        w_hour: 0,
        w_minute: 0,
        w_second: 0,
        w_milliseconds: 0,
    };
    unsafe { GetLocalTime(&mut st) };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        st.w_year, st.w_month, st.w_day, st.w_hour, st.w_minute, st.w_second
    )
}

pub fn open_path_in_shell(path: &Path) {
    let s = path.to_string_lossy().to_string();
    let _ = Command::new("cmd")
        .args(["/C", "start", "", &s])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
}

/// Return current foreground HWND only if it belongs to a process other than self.
pub fn current_external_foreground_hwnd() -> Option<usize> {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.is_null() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, &mut pid);
        if pid == 0 || pid == GetCurrentProcessId() {
            return None;
        }
        Some(fg as usize)
    }
}

pub fn window_title(hwnd: usize) -> String {
    if hwnd == 0 {
        return String::new();
    }
    unsafe {
        let h = hwnd as *mut c_void;
        if IsWindow(h) == 0 {
            return String::new();
        }
        let len = GetWindowTextLengthW(h);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; (len as usize) + 1];
        let copied = GetWindowTextW(h, buf.as_mut_ptr(), buf.len() as i32);
        if copied <= 0 {
            return String::new();
        }
        String::from_utf16_lossy(&buf[..copied as usize]).trim().to_string()
    }
}

/// If our own GUI currently holds focus, restore focus to `target_hwnd` before sending Ctrl+V.
pub fn focus_window_if_self_active(target_hwnd: usize) -> bool {
    if target_hwnd == 0 {
        return false;
    }
    unsafe {
        let target = target_hwnd as *mut c_void;
        if IsWindow(target) == 0 {
            return false;
        }
        let fg = GetForegroundWindow();
        if fg == target {
            return true;
        }
        let mut fg_pid = 0u32;
        let fg_tid = if !fg.is_null() {
            GetWindowThreadProcessId(fg, &mut fg_pid)
        } else {
            0
        };
        let self_pid = GetCurrentProcessId();
        if fg_pid != 0 && fg_pid != self_pid {
            // Another external app is already active — respect user's current focus!
            return true;
        }

        if IsIconic(target) != 0 {
            ShowWindow(target, SW_RESTORE);
        }

        let mut target_pid = 0u32;
        let target_tid = GetWindowThreadProcessId(target, &mut target_pid);
        let cur_tid = GetCurrentThreadId();
        let attached_fg = fg_tid != 0 && fg_tid != cur_tid && AttachThreadInput(cur_tid, fg_tid, 1) != 0;
        let attached_target = target_tid != 0
            && target_tid != cur_tid
            && target_tid != fg_tid
            && AttachThreadInput(cur_tid, target_tid, 1) != 0;

        BringWindowToTop(target);
        SetForegroundWindow(target);

        if attached_target {
            AttachThreadInput(cur_tid, target_tid, 0);
        }
        if attached_fg {
            AttachThreadInput(cur_tid, fg_tid, 0);
        }
    }
    thread::sleep(Duration::from_millis(85));
    true
}

pub struct SingleInstanceMutex {
    handle: *mut c_void,
}

impl SingleInstanceMutex {
    pub fn acquire(name: &str) -> Result<Option<Self>, String> {
        let mut wide: Vec<u16> = name.encode_utf16().collect();
        wide.push(0);
        let handle = unsafe { CreateMutexW(ptr::null_mut(), 0, wide.as_ptr()) };
        if handle.is_null() {
            return Err(format!("CreateMutexW failed (err={})", unsafe { GetLastError() }));
        }
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            unsafe { CloseHandle(handle) };
            return Ok(None);
        }
        Ok(Some(Self { handle }))
    }
}

impl Drop for SingleInstanceMutex {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe { CloseHandle(self.handle) };
            self.handle = ptr::null_mut();
        }
    }
}

fn open_clipboard_retry(attempts: usize, delay_ms: u64) -> bool {
    for _ in 0..attempts {
        if unsafe { OpenClipboard(ptr::null_mut()) } != 0 {
            return true;
        }
        thread::sleep(Duration::from_millis(delay_ms));
    }
    false
}

pub fn get_clipboard_text() -> Option<String> {
    if !open_clipboard_retry(10, 15) {
        return None;
    }
    let result = unsafe {
        if IsClipboardFormatAvailable(CF_UNICODETEXT) == 0 {
            None
        } else {
            let handle = GetClipboardData(CF_UNICODETEXT);
            if handle.is_null() {
                None
            } else {
                let ptr = GlobalLock(handle) as *const u16;
                if ptr.is_null() {
                    None
                } else {
                    let mut len = 0usize;
                    while *ptr.add(len) != 0 {
                        len += 1;
                    }
                    let slice = std::slice::from_raw_parts(ptr, len);
                    let text = String::from_utf16_lossy(slice);
                    GlobalUnlock(handle);
                    Some(text)
                }
            }
        }
    };
    unsafe { CloseClipboard() };
    result
}

pub fn set_clipboard_text(text: &str) -> bool {
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    wide.push(0);
    let byte_len = wide.len() * 2;
    if !open_clipboard_retry(10, 15) {
        return false;
    }
    let ok = unsafe {
        if EmptyClipboard() == 0 {
            false
        } else {
            let hmem = GlobalAlloc(GMEM_MOVEABLE, byte_len);
            if hmem.is_null() {
                false
            } else {
                let dst = GlobalLock(hmem) as *mut u16;
                if dst.is_null() {
                    GlobalFree(hmem);
                    false
                } else {
                    ptr::copy_nonoverlapping(wide.as_ptr(), dst, wide.len());
                    GlobalUnlock(hmem);
                    if SetClipboardData(CF_UNICODETEXT, hmem).is_null() {
                        GlobalFree(hmem);
                        false
                    } else {
                        true
                    }
                }
            }
        }
    };
    unsafe { CloseClipboard() };
    ok
}

fn is_vk_down(vk: i32) -> bool {
    unsafe { (GetAsyncKeyState(vk) as u16) & 0x8000 != 0 }
}

fn wait_modifiers_released(timeout_ms: u64) {
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    while Instant::now() < deadline {
        if !MODIFIER_VKS.iter().any(|&vk| is_vk_down(vk)) {
            return;
        }
        thread::sleep(Duration::from_millis(15));
    }
}

fn make_key_input(vk: u16, keyup: bool) -> INPUT {
    let scan = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) as u16 };
    INPUT {
        r#type: INPUT_KEYBOARD,
        u: InputUnion {
            ki: KEYBDINPUT {
                w_vk: vk,
                w_scan: scan,
                dw_flags: if keyup { KEYEVENTF_KEYUP } else { 0 },
                time: 0,
                dw_extra_info: 0,
            },
        },
    }
}

/// Stepped `SendInput` Ctrl+V with hardware scan codes for reliable Electron/Chromium/WebView2 pasting.
pub fn send_ctrl_v() -> bool {
    let seq = [
        make_key_input(VK_LCONTROL as u16, false),
        make_key_input(VK_V, false),
        make_key_input(VK_V, true),
        make_key_input(VK_LCONTROL as u16, true),
    ];
    let cb = std::mem::size_of::<INPUT>() as i32;
    let mut all_ok = true;
    for (idx, inp) in seq.iter().enumerate() {
        let sent = unsafe { SendInput(1, inp as *const INPUT, cb) };
        if sent != 1 {
            all_ok = false;
        }
        if idx < seq.len() - 1 {
            thread::sleep(Duration::from_millis(20));
        }
    }
    all_ok
}

pub fn paste_text_to_target(
    text: &str,
    target_hwnd: usize,
    restore_clipboard: bool,
    paste_delay_ms: u64,
    restore_delay_ms: u64,
) -> bool {
    if text.is_empty() {
        return false;
    }
    let previous = if restore_clipboard { get_clipboard_text() } else { None };
    if !set_clipboard_text(text) {
        return false;
    }
    wait_modifiers_released(450);
    focus_window_if_self_active(target_hwnd);
    if paste_delay_ms > 0 {
        thread::sleep(Duration::from_millis(paste_delay_ms));
    }
    let ok = send_ctrl_v();
    if restore_clipboard {
        if let Some(prev) = previous {
            if restore_delay_ms > 0 {
                thread::sleep(Duration::from_millis(restore_delay_ms));
            }
            set_clipboard_text(&prev);
        }
    }
    ok
}

#[allow(dead_code)]
pub fn paste_text(text: &str, restore_clipboard: bool, paste_delay_ms: u64, restore_delay_ms: u64) -> bool {
    paste_text_to_target(text, 0, restore_clipboard, paste_delay_ms, restore_delay_ms)
}

pub fn play_cue(kind: &str, enabled: bool) {
    if !enabled {
        return;
    }
    let (freq, dur) = match kind {
        "start" => (880, 65),
        "stop" => (587, 65),
        "done" => (1175, 45),
        "empty" => (392, 90),
        "error" => (280, 160),
        _ => return,
    };
    thread::spawn(move || unsafe {
        Beep(freq, dur);
    });
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyEvent {
    Toggle,
    Start,
    Stop,
    Cancel,
}

struct HookShared {
    hotkey: String,
    input_mode: String,
    swallow_hotkey: bool,
    is_trigger_held: bool,
    is_recording: bool,
    ctrl_pending: bool,
    ctrl_used_as_combo: bool,
    ctrl_started: bool,
    thread_id: u32,
    hook_handle: usize,
    sender: Option<Sender<HotkeyEvent>>,
}

fn hook_shared() -> &'static Mutex<HookShared> {
    static SHARED: OnceLock<Mutex<HookShared>> = OnceLock::new();
    SHARED.get_or_init(|| {
        Mutex::new(HookShared {
            hotkey: "lctrl".to_string(),
            input_mode: "toggle".to_string(),
            swallow_hotkey: true,
            is_trigger_held: false,
            is_recording: false,
            ctrl_pending: false,
            ctrl_used_as_combo: false,
            ctrl_started: false,
            thread_id: 0,
            hook_handle: 0,
            sender: None,
        })
    })
}

pub fn set_recording_state(recording: bool) {
    if let Ok(mut st) = hook_shared().lock() {
        st.is_recording = recording;
    }
}

pub fn update_hook_config(hotkey: &str, input_mode: &str, swallow_hotkey: bool) {
    if let Ok(mut st) = hook_shared().lock() {
        st.hotkey = hotkey.trim().to_ascii_lowercase();
        st.input_mode = input_mode.trim().to_ascii_lowercase();
        st.swallow_hotkey = swallow_hotkey;
        st.is_trigger_held = false;
        st.ctrl_pending = false;
        st.ctrl_used_as_combo = false;
        st.ctrl_started = false;
    }
}

fn hotkey_spec(hotkey: &str) -> (u32, bool, bool, bool) {
    match hotkey.trim().to_ascii_lowercase().as_str() {
        "lctrl" => (VK_LCONTROL as u32, false, false, false),
        "ctrl+shift+space" => (VK_SPACE, true, true, false),
        "rctrl" => (VK_RCONTROL, false, false, false),
        "alt+space" => (VK_SPACE, false, false, true),
        "f9" => (VK_F9, false, false, false),
        _ => (VK_LCONTROL as u32, false, false, false),
    }
}

unsafe extern "system" fn ll_keyboard_proc(n_code: i32, w_param: usize, l_param: isize) -> isize {
    let hhk;
    if n_code >= 0 {
        let kb = &*(l_param as *const KBDLLHOOKSTRUCT);
        if (kb.flags & LLKHF_INJECTED) != 0 {
            let h = hook_shared().lock().map(|s| s.hook_handle).unwrap_or(0);
            return CallNextHookEx(h as *mut c_void, n_code, w_param, l_param);
        }

        let is_down = w_param == WM_KEYDOWN || w_param == WM_SYSKEYDOWN;
        let is_up = w_param == WM_KEYUP || w_param == WM_SYSKEYUP;
        let mut emit: Option<(Sender<HotkeyEvent>, HotkeyEvent)> = None;
        let mut arm_timer_tid: u32 = 0;
        let mut swallow_this = false;

        {
            if let Ok(mut st) = hook_shared().lock() {
                hhk = st.hook_handle;
                let ctrl_hold_vk = if st.hotkey.eq_ignore_ascii_case("lctrl") {
                    Some(VK_LCONTROL as u32)
                } else if st.hotkey.eq_ignore_ascii_case("rctrl") {
                    Some(VK_RCONTROL)
                } else {
                    None
                };
                if let Some(target_vk) = ctrl_hold_vk {
                    // Never swallow VK_LCONTROL / VK_RCONTROL so Ctrl+C / Ctrl+V / Ctrl+Z etc. work natively.
                    if kb.vk_code == target_vk {
                        if is_down && !st.is_trigger_held {
                            st.is_trigger_held = true;
                            st.ctrl_pending = true;
                            st.ctrl_used_as_combo = false;
                            st.ctrl_started = false;
                            arm_timer_tid = st.thread_id;
                        } else if is_up && st.is_trigger_held {
                            st.is_trigger_held = false;
                            if st.input_mode.eq_ignore_ascii_case("push_to_talk") {
                                st.ctrl_pending = false;
                                if st.ctrl_started {
                                    st.ctrl_started = false;
                                    if let Some(tx) = &st.sender {
                                        emit = Some((tx.clone(), HotkeyEvent::Stop));
                                    }
                                }
                            } else {
                                // In toggle mode, a quick single Ctrl tap stops an active recording.
                                if st.ctrl_pending
                                    && !st.ctrl_used_as_combo
                                    && !st.ctrl_started
                                    && st.is_recording
                                {
                                    if let Some(tx) = &st.sender {
                                        emit = Some((tx.clone(), HotkeyEvent::Toggle));
                                    }
                                }
                                st.ctrl_pending = false;
                                st.ctrl_started = false;
                            }
                        }
                    } else if is_down && st.is_trigger_held {
                        st.ctrl_used_as_combo = true;
                        st.ctrl_pending = false;
                        if st.input_mode.eq_ignore_ascii_case("push_to_talk") && st.ctrl_started {
                            st.ctrl_started = false;
                            if let Some(tx) = &st.sender {
                                emit = Some((tx.clone(), HotkeyEvent::Cancel));
                            }
                        }
                    }
                } else {
                    let (trigger_vk, need_ctrl, need_shift, need_alt) = hotkey_spec(&st.hotkey);
                    if kb.vk_code == trigger_vk {
                        if is_down {
                            if st.is_trigger_held {
                                swallow_this = st.swallow_hotkey;
                            } else {
                                let ctrl_down = is_vk_down(VK_CONTROL)
                                    || is_vk_down(VK_LCONTROL)
                                    || is_vk_down(VK_RCONTROL as i32);
                                let shift_down = is_vk_down(VK_SHIFT)
                                    || is_vk_down(VK_LSHIFT)
                                    || is_vk_down(VK_RSHIFT);
                                let alt_down = (kb.flags & LLKHF_ALTDOWN) != 0
                                    || is_vk_down(VK_MENU)
                                    || is_vk_down(VK_LMENU)
                                    || is_vk_down(VK_RMENU);

                                let mut matched = true;
                                if need_ctrl && !ctrl_down {
                                    matched = false;
                                }
                                if need_shift && !shift_down {
                                    matched = false;
                                }
                                if need_alt && (!alt_down || ctrl_down) {
                                    matched = false;
                                }
                                if matched {
                                    st.is_trigger_held = true;
                                    swallow_this = st.swallow_hotkey;
                                    let ev = if st.input_mode.eq_ignore_ascii_case("push_to_talk") {
                                        HotkeyEvent::Start
                                    } else {
                                        HotkeyEvent::Toggle
                                    };
                                    if let Some(tx) = &st.sender {
                                        emit = Some((tx.clone(), ev));
                                    }
                                }
                            }
                        } else if is_up && st.is_trigger_held {
                            st.is_trigger_held = false;
                            swallow_this = st.swallow_hotkey;
                            if st.input_mode.eq_ignore_ascii_case("push_to_talk") {
                                if let Some(tx) = &st.sender {
                                    emit = Some((tx.clone(), HotkeyEvent::Stop));
                                }
                            }
                        }
                    }
                }
            } else {
                hhk = 0;
            }
        }

        if arm_timer_tid != 0 {
            PostThreadMessageW(arm_timer_tid, WM_APP_ARM_CTRL, 0, 0);
        }
        if let Some((tx, ev)) = emit {
            let _ = tx.send(ev);
        }
        if swallow_this {
            return 1;
        }
        return CallNextHookEx(hhk as *mut c_void, n_code, w_param, l_param);
    }

    let h = hook_shared().lock().map(|s| s.hook_handle).unwrap_or(0);
    CallNextHookEx(h as *mut c_void, n_code, w_param, l_param)
}

pub struct GlobalHotkeyHook {
    thread_id: u32,
    handle: Option<JoinHandle<()>>,
}

impl GlobalHotkeyHook {
    pub fn start(
        hotkey: &str,
        input_mode: &str,
        swallow_hotkey: bool,
        sender: Sender<HotkeyEvent>,
    ) -> Result<Self, String> {
        {
            let mut st = hook_shared().lock().map_err(|_| "hook mutex poisoned".to_string())?;
            st.hotkey = hotkey.trim().to_ascii_lowercase();
            st.input_mode = input_mode.trim().to_ascii_lowercase();
            st.swallow_hotkey = swallow_hotkey;
            st.is_trigger_held = false;
            st.ctrl_pending = false;
            st.ctrl_used_as_combo = false;
            st.ctrl_started = false;
            st.sender = Some(sender);
        }

        let ready = Arc::new((Mutex::new(Option::<Result<u32, String>>::None), std::sync::Condvar::new()));
        let ready_bg = Arc::clone(&ready);

        let handle = thread::Builder::new()
            .name("GlobalHotkeyHook".into())
            .spawn(move || {
                let tid = unsafe { GetCurrentThreadId() };
                let hhk = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, ll_keyboard_proc, ptr::null_mut(), 0) };
                if hhk.is_null() {
                    let err = format!("SetWindowsHookExW failed (err={})", unsafe { GetLastError() });
                    let (lock, cv) = &*ready_bg;
                    if let Ok(mut g) = lock.lock() {
                        *g = Some(Err(err));
                        cv.notify_all();
                    }
                    return;
                }
                if let Ok(mut st) = hook_shared().lock() {
                    st.hook_handle = hhk as usize;
                    st.thread_id = tid;
                }
                {
                    let (lock, cv) = &*ready_bg;
                    if let Ok(mut g) = lock.lock() {
                        *g = Some(Ok(tid));
                        cv.notify_all();
                    }
                }

                let mut msg = MSG {
                    hwnd: ptr::null_mut(),
                    message: 0,
                    w_param: 0,
                    l_param: 0,
                    time: 0,
                    pt: POINT { x: 0, y: 0 },
                };
                let mut ctrl_timer_id: usize = 0;
                unsafe {
                    while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
                        if msg.message == WM_APP_ARM_CTRL {
                            if ctrl_timer_id != 0 {
                                KillTimer(ptr::null_mut(), ctrl_timer_id);
                            }
                            ctrl_timer_id = SetTimer(ptr::null_mut(), 0, 220, ptr::null_mut());
                            continue;
                        }
                        if msg.message == WM_TIMER && msg.w_param == ctrl_timer_id && ctrl_timer_id != 0 {
                            KillTimer(ptr::null_mut(), ctrl_timer_id);
                            ctrl_timer_id = 0;
                            let mut emit: Option<(Sender<HotkeyEvent>, HotkeyEvent)> = None;
                            if let Ok(mut st) = hook_shared().lock() {
                                if (st.hotkey.eq_ignore_ascii_case("lctrl")
                                    || st.hotkey.eq_ignore_ascii_case("rctrl"))
                                    && st.is_trigger_held
                                    && st.ctrl_pending
                                    && !st.ctrl_used_as_combo
                                {
                                    st.ctrl_pending = false;
                                    st.ctrl_started = true;
                                    let ev = if st.input_mode.eq_ignore_ascii_case("push_to_talk") {
                                        HotkeyEvent::Start
                                    } else {
                                        HotkeyEvent::Toggle
                                    };
                                    if let Some(tx) = &st.sender {
                                        emit = Some((tx.clone(), ev));
                                    }
                                }
                            }
                            if let Some((tx, ev)) = emit {
                                let _ = tx.send(ev);
                            }
                            continue;
                        }
                        TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                    if ctrl_timer_id != 0 {
                        KillTimer(ptr::null_mut(), ctrl_timer_id);
                    }
                    UnhookWindowsHookEx(hhk);
                }
                if let Ok(mut st) = hook_shared().lock() {
                    st.hook_handle = 0;
                    st.thread_id = 0;
                    st.sender = None;
                }
            })
            .map_err(|e| format!("failed to spawn hook thread: {e}"))?;

        let (lock, cv) = &*ready;
        let mut guard = lock.lock().map_err(|_| "hook startup poisoned".to_string())?;
        while guard.is_none() {
            let (g, timeout) = cv
                .wait_timeout(guard, Duration::from_secs(3))
                .map_err(|_| "hook startup wait error".to_string())?;
            guard = g;
            if timeout.timed_out() && guard.is_none() {
                return Err("timed out waiting for WH_KEYBOARD_LL hook startup".to_string());
            }
        }
        match guard.take().unwrap() {
            Ok(tid) => Ok(Self { thread_id: tid, handle: Some(handle) }),
            Err(e) => {
                let _ = handle.join();
                Err(e)
            }
        }
    }

    pub fn set_config(&self, hotkey: &str, input_mode: &str, swallow_hotkey: bool) {
        if let Ok(mut st) = hook_shared().lock() {
            st.hotkey = hotkey.trim().to_ascii_lowercase();
            st.input_mode = input_mode.trim().to_ascii_lowercase();
            st.swallow_hotkey = swallow_hotkey;
            st.is_trigger_held = false;
            st.ctrl_pending = false;
            st.ctrl_used_as_combo = false;
            st.ctrl_started = false;
        }
    }

    pub fn stop(&mut self) {
        if let Some(handle) = self.handle.take() {
            if self.thread_id != 0 {
                unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0) };
            }
            let _ = handle.join();
            self.thread_id = 0;
        }
    }
}

impl Drop for GlobalHotkeyHook {
    fn drop(&mut self) {
        self.stop();
    }
}

#[allow(dead_code)]
pub fn wide_null(path: &Path) -> Vec<u16> {
    let mut v: Vec<u16> = path.as_os_str().encode_wide().collect();
    v.push(0);
    v
}
