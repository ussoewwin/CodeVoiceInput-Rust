#![allow(clippy::upper_case_acronyms)]

//! Native Win32 notification-area (system tray) icon with minimize-to-tray support.
//! Zero external crates: uses `shell32::Shell_NotifyIconW` and a lightweight hidden `WS_POPUP` window.

use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::win32_io;

const WM_NULL: u32 = 0x0000;
const WM_DESTROY: u32 = 0x0002;
const WM_TIMER: u32 = 0x0113;
const WM_LBUTTONUP: usize = 0x0202;
const WM_LBUTTONDBLCLK: usize = 0x0203;
const WM_RBUTTONUP: usize = 0x0205;
const WM_CONTEXTMENU: usize = 0x007B;
const WM_APP_TRAY: u32 = 0x8010;
const WM_APP_TIP: u32 = 0x8011;
const WM_APP_QUIT: u32 = 0x8012;
const WM_APP_RESTORE: u32 = 0x8013;

const TIMER_MINIMIZE_ID: usize = 1;
const TRAY_ICON_UID: u32 = 1;

const NIM_ADD: u32 = 0x0000_0000;
const NIM_MODIFY: u32 = 0x0000_0001;
const NIM_DELETE: u32 = 0x0000_0002;
const NIF_MESSAGE: u32 = 0x0000_0001;
const NIF_ICON: u32 = 0x0000_0002;
const NIF_TIP: u32 = 0x0000_0004;

const WS_POPUP: u32 = 0x8000_0000;
const SW_HIDE: i32 = 0;
const SW_SHOW: i32 = 5;
const SW_RESTORE: i32 = 9;

const IMAGE_ICON: u32 = 1;
const LR_SHARED: u32 = 0x0000_8000;
const IDI_APPLICATION: usize = 32512;

const MF_STRING: u32 = 0x0000_0000;
const MF_SEPARATOR: u32 = 0x0000_0800;
const TPM_LEFTALIGN: u32 = 0x0000;
const TPM_BOTTOMALIGN: u32 = 0x0020;
const TPM_RIGHTBUTTON: u32 = 0x0002;
const TPM_RETURNCMD: u32 = 0x0100;
const TPM_NONOTIFY: u32 = 0x0080;

const CMD_SHOW: usize = 1001;
const CMD_TOGGLE_RECORD: usize = 1002;
const CMD_UNLOAD_MODEL: usize = 1003;
const CMD_EXIT: usize = 1004;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayEvent {
    Show,
    ToggleRecord,
    UnloadModel,
    Exit,
}

#[repr(C)]
struct GUID {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

#[repr(C)]
struct NOTIFYICONDATAW {
    cb_size: u32,
    h_wnd: *mut c_void,
    u_id: u32,
    u_flags: u32,
    u_callback_message: u32,
    h_icon: *mut c_void,
    sz_tip: [u16; 128],
    dw_state: u32,
    dw_state_mask: u32,
    sz_info: [u16; 256],
    u_timeout_or_version: u32,
    sz_info_title: [u16; 64],
    dw_info_flags: u32,
    guid_item: GUID,
    h_balloon_icon: *mut c_void,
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

type WndProc = unsafe extern "system" fn(*mut c_void, u32, usize, isize) -> isize;

#[repr(C)]
struct WNDCLASSEXW {
    cb_size: u32,
    style: u32,
    lpfn_wnd_proc: Option<WndProc>,
    cb_cls_extra: i32,
    cb_wnd_extra: i32,
    h_instance: *mut c_void,
    h_icon: *mut c_void,
    h_cursor: *mut c_void,
    hbr_background: *mut c_void,
    lpsz_menu_name: *const u16,
    lpsz_class_name: *const u16,
    h_icon_sm: *mut c_void,
}

#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(lp_module_name: *const u16) -> *mut c_void;
}

#[link(name = "user32")]
extern "system" {
    fn RegisterClassExW(lpwcx: *const WNDCLASSEXW) -> u16;
    fn RegisterWindowMessageW(lp_string: *const u16) -> u32;
    fn CreateWindowExW(
        dw_ex_style: u32,
        lp_class_name: *const u16,
        lp_window_name: *const u16,
        dw_style: u32,
        x: i32,
        y: i32,
        n_width: i32,
        n_height: i32,
        hwnd_parent: *mut c_void,
        h_menu: *mut c_void,
        h_instance: *mut c_void,
        lp_param: *mut c_void,
    ) -> *mut c_void;
    fn DefWindowProcW(hwnd: *mut c_void, msg: u32, w_param: usize, l_param: isize) -> isize;
    fn DestroyWindow(hwnd: *mut c_void) -> i32;
    fn GetMessageW(lp_msg: *mut MSG, hwnd: *mut c_void, w_msg_filter_min: u32, w_msg_filter_max: u32) -> i32;
    fn TranslateMessage(lp_msg: *const MSG) -> i32;
    fn DispatchMessageW(lp_msg: *const MSG) -> isize;
    fn PostMessageW(hwnd: *mut c_void, msg: u32, w_param: usize, l_param: isize) -> i32;
    fn PostQuitMessage(n_exit_code: i32);
    fn SetTimer(hwnd: *mut c_void, n_id_event: usize, u_elapse: u32, lp_timer_func: *mut c_void) -> usize;
    fn KillTimer(hwnd: *mut c_void, u_id_event: usize) -> i32;
    fn LoadImageW(
        h_inst: *mut c_void,
        name: *const u16,
        u_type: u32,
        cx: i32,
        cy: i32,
        fu_load: u32,
    ) -> *mut c_void;
    fn LoadIconW(h_instance: *mut c_void, lp_icon_name: *const u16) -> *mut c_void;
    fn DestroyIcon(h_icon: *mut c_void) -> i32;
    fn CreatePopupMenu() -> *mut c_void;
    fn AppendMenuW(h_menu: *mut c_void, u_flags: u32, u_id_new_item: usize, lp_new_item: *const u16) -> i32;
    fn SetMenuDefaultItem(h_menu: *mut c_void, u_item: u32, f_by_pos: u32) -> i32;
    fn TrackPopupMenu(
        h_menu: *mut c_void,
        u_flags: u32,
        x: i32,
        y: i32,
        n_reserved: i32,
        h_wnd: *mut c_void,
        prc_rect: *const c_void,
    ) -> i32;
    fn DestroyMenu(h_menu: *mut c_void) -> i32;
    fn GetCursorPos(lp_point: *mut POINT) -> i32;
    fn SetForegroundWindow(hwnd: *mut c_void) -> i32;
    fn ShowWindow(hwnd: *mut c_void, n_cmd_show: i32) -> i32;
    fn IsWindow(hwnd: *mut c_void) -> i32;
    fn IsIconic(hwnd: *mut c_void) -> i32;
    fn IsWindowVisible(hwnd: *mut c_void) -> i32;
    fn GetSystemMetrics(n_index: i32) -> i32;
}

const SM_CXSMICON: i32 = 49;
const SM_CYSMICON: i32 = 50;

#[link(name = "shell32")]
extern "system" {
    fn Shell_NotifyIconW(dw_message: u32, lp_data: *const NOTIFYICONDATAW) -> i32;
}

fn wide_null(s: &str) -> Vec<u16> {
    let mut v: Vec<u16> = s.encode_utf16().collect();
    v.push(0);
    v
}

fn write_tip(dst: &mut [u16; 128], text: &str) {
    dst.fill(0);
    let mut n = 0usize;
    for ch in text.encode_utf16() {
        if n >= 127 {
            break;
        }
        dst[n] = ch;
        n += 1;
    }
}

struct TrayShared {
    tooltip: String,
    main_hwnd: usize,
    taskbar_created_msg: u32,
    h_icon: usize,
    minimize_enabled: AtomicBool,
    sender: Option<Sender<TrayEvent>>,
    notify_repaint: Option<Arc<dyn Fn() + Send + Sync>>,
}

fn tray_shared() -> &'static Mutex<TrayShared> {
    static SHARED: OnceLock<Mutex<TrayShared>> = OnceLock::new();
    SHARED.get_or_init(|| {
        Mutex::new(TrayShared {
            tooltip: "CodeVoiceInput".to_string(),
            main_hwnd: 0,
            taskbar_created_msg: 0,
            h_icon: 0,
            minimize_enabled: AtomicBool::new(true),
            sender: None,
            notify_repaint: None,
        })
    })
}

fn make_nid(hwnd: *mut c_void, h_icon: *mut c_void, tip: &str, flags: u32) -> NOTIFYICONDATAW {
    let mut nid = NOTIFYICONDATAW {
        cb_size: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        h_wnd: hwnd,
        u_id: TRAY_ICON_UID,
        u_flags: flags,
        u_callback_message: WM_APP_TRAY,
        h_icon,
        sz_tip: [0u16; 128],
        dw_state: 0,
        dw_state_mask: 0,
        sz_info: [0u16; 256],
        u_timeout_or_version: 0,
        sz_info_title: [0u16; 64],
        dw_info_flags: 0,
        guid_item: GUID {
            data1: 0,
            data2: 0,
            data3: 0,
            data4: [0u8; 8],
        },
        h_balloon_icon: ptr::null_mut(),
    };
    write_tip(&mut nid.sz_tip, tip);
    nid
}

fn restore_main_window() {
    let (mut main_hwnd, repaint) = {
        let Ok(st) = tray_shared().lock() else {
            return;
        };
        (st.main_hwnd, st.notify_repaint.clone())
    };
    if main_hwnd == 0 || unsafe { IsWindow(main_hwnd as *mut c_void) } == 0 {
        if let Some(h) = win32_io::find_self_main_hwnd() {
            main_hwnd = h;
            if let Ok(mut st) = tray_shared().lock() {
                st.main_hwnd = h;
            }
        }
    }
    if main_hwnd != 0 {
        unsafe {
            let h = main_hwnd as *mut c_void;
            if IsIconic(h) != 0 {
                ShowWindow(h, SW_RESTORE);
            } else {
                ShowWindow(h, SW_SHOW);
            }
            SetForegroundWindow(h);
        }
    }
    if let Some(cb) = repaint {
        cb();
    }
}

fn emit_event(ev: TrayEvent) {
    let tx = tray_shared().lock().ok().and_then(|s| s.sender.clone());
    if let Some(tx) = tx {
        let _ = tx.send(ev);
    }
}

unsafe fn show_context_menu(hwnd: *mut c_void) {
    let hmenu = CreatePopupMenu();
    if hmenu.is_null() {
        return;
    }
    let show_lbl = wide_null("ウィンドウを表示");
    let rec_lbl = wide_null("録音開始 / 停止");
    let vram_lbl = wide_null("VRAM 解放");
    let exit_lbl = wide_null("終了");

    AppendMenuW(hmenu, MF_STRING, CMD_SHOW, show_lbl.as_ptr());
    SetMenuDefaultItem(hmenu, CMD_SHOW as u32, 0);
    AppendMenuW(hmenu, MF_STRING, CMD_TOGGLE_RECORD, rec_lbl.as_ptr());
    AppendMenuW(hmenu, MF_STRING, CMD_UNLOAD_MODEL, vram_lbl.as_ptr());
    AppendMenuW(hmenu, MF_SEPARATOR, 0, ptr::null());
    AppendMenuW(hmenu, MF_STRING, CMD_EXIT, exit_lbl.as_ptr());

    let mut pt = POINT { x: 0, y: 0 };
    GetCursorPos(&mut pt);
    SetForegroundWindow(hwnd);
    let cmd = TrackPopupMenu(
        hmenu,
        TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
        pt.x,
        pt.y,
        0,
        hwnd,
        ptr::null(),
    ) as usize;
    PostMessageW(hwnd, WM_NULL, 0, 0);
    DestroyMenu(hmenu);

    match cmd {
        CMD_SHOW => {
            restore_main_window();
            emit_event(TrayEvent::Show);
        }
        CMD_TOGGLE_RECORD => emit_event(TrayEvent::ToggleRecord),
        CMD_UNLOAD_MODEL => emit_event(TrayEvent::UnloadModel),
        CMD_EXIT => emit_event(TrayEvent::Exit),
        _ => {}
    }
}

unsafe extern "system" fn tray_wnd_proc(
    hwnd: *mut c_void,
    msg: u32,
    w_param: usize,
    l_param: isize,
) -> isize {
    let taskbar_msg = tray_shared()
        .lock()
        .map(|s| s.taskbar_created_msg)
        .unwrap_or(0);

    if taskbar_msg != 0 && msg == taskbar_msg {
        if let Ok(st) = tray_shared().lock() {
            let nid = make_nid(
                hwnd,
                st.h_icon as *mut c_void,
                &st.tooltip,
                NIF_MESSAGE | NIF_ICON | NIF_TIP,
            );
            Shell_NotifyIconW(NIM_ADD, &nid);
        }
        return 0;
    }

    match msg {
        WM_APP_TRAY => {
            let ev = (l_param as usize) & 0xFFFF;
            match ev {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
                    restore_main_window();
                    emit_event(TrayEvent::Show);
                }
                WM_RBUTTONUP | WM_CONTEXTMENU => {
                    show_context_menu(hwnd);
                }
                _ => {}
            }
            0
        }
        WM_APP_TIP => {
            if let Ok(st) = tray_shared().lock() {
                let nid = make_nid(hwnd, st.h_icon as *mut c_void, &st.tooltip, NIF_TIP);
                Shell_NotifyIconW(NIM_MODIFY, &nid);
            }
            0
        }
        WM_APP_RESTORE => {
            restore_main_window();
            0
        }
        WM_APP_QUIT => {
            DestroyWindow(hwnd);
            0
        }
        WM_TIMER if w_param == TIMER_MINIMIZE_ID => {
            let (min_enabled, mut main_hwnd) = {
                let Ok(st) = tray_shared().lock() else {
                    return 0;
                };
                (st.minimize_enabled.load(Ordering::Relaxed), st.main_hwnd)
            };
            if min_enabled {
                if main_hwnd == 0 || IsWindow(main_hwnd as *mut c_void) == 0 {
                    if let Some(h) = win32_io::find_self_main_hwnd() {
                        main_hwnd = h;
                        if let Ok(mut st) = tray_shared().lock() {
                            st.main_hwnd = h;
                        }
                    }
                }
                if main_hwnd != 0 {
                    let h = main_hwnd as *mut c_void;
                    if IsWindowVisible(h) != 0 && IsIconic(h) != 0 {
                        ShowWindow(h, SW_HIDE);
                    }
                }
            }
            0
        }
        WM_DESTROY => {
            KillTimer(hwnd, TIMER_MINIMIZE_ID);
            let nid = make_nid(hwnd, ptr::null_mut(), "", 0);
            Shell_NotifyIconW(NIM_DELETE, &nid);
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, w_param, l_param),
    }
}

pub struct TrayIcon {
    hwnd: usize,
    owned_icon: usize,
    handle: Option<JoinHandle<()>>,
}

impl TrayIcon {
    pub fn start(
        minimize_to_tray: bool,
        sender: Sender<TrayEvent>,
        notify_repaint: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> Result<Self, String> {
        {
            let mut st = tray_shared().lock().map_err(|_| "tray mutex poisoned".to_string())?;
            st.tooltip = "CodeVoiceInput — 起動中".to_string();
            st.main_hwnd = 0;
            st.minimize_enabled.store(minimize_to_tray, Ordering::Relaxed);
            st.sender = Some(sender);
            st.notify_repaint = notify_repaint;
        }

        let ready = Arc::new((
            Mutex::new(Option::<Result<(usize, usize), String>>::None),
            Condvar::new(),
        ));
        let ready_bg = Arc::clone(&ready);

        let handle = thread::Builder::new()
            .name("SystemTray".into())
            .spawn(move || unsafe {
                let h_inst = GetModuleHandleW(ptr::null());
                let class_name = wide_null("CodeVoiceInputTrayClass");
                let wc = WNDCLASSEXW {
                    cb_size: std::mem::size_of::<WNDCLASSEXW>() as u32,
                    style: 0,
                    lpfn_wnd_proc: Some(tray_wnd_proc),
                    cb_cls_extra: 0,
                    cb_wnd_extra: 0,
                    h_instance: h_inst,
                    h_icon: ptr::null_mut(),
                    h_cursor: ptr::null_mut(),
                    hbr_background: ptr::null_mut(),
                    lpsz_menu_name: ptr::null(),
                    lpsz_class_name: class_name.as_ptr(),
                    h_icon_sm: ptr::null_mut(),
                };
                RegisterClassExW(&wc);

                let win_title = wide_null("CodeVoiceInputTray");
                let hwnd = CreateWindowExW(
                    0,
                    class_name.as_ptr(),
                    win_title.as_ptr(),
                    WS_POPUP,
                    0,
                    0,
                    0,
                    0,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    h_inst,
                    ptr::null_mut(),
                );
                if hwnd.is_null() {
                    let (lock, cv) = &*ready_bg;
                    if let Ok(mut g) = lock.lock() {
                        *g = Some(Err("CreateWindowExW failed for system tray".to_string()));
                        cv.notify_all();
                    }
                    return;
                }

                // Prefer embedded resource icon #1 (assets/app.ico); fallback to generic app icon.
                let cx = GetSystemMetrics(SM_CXSMICON).max(16);
                let cy = GetSystemMetrics(SM_CYSMICON).max(16);
                let mut h_icon = LoadImageW(h_inst, 1usize as *const u16, IMAGE_ICON, cx, cy, 0);
                let mut owned_icon: usize = 0;
                if !h_icon.is_null() {
                    owned_icon = h_icon as usize;
                } else {
                    h_icon = LoadIconW(ptr::null_mut(), IDI_APPLICATION as *const u16);
                    let _ = LR_SHARED;
                }

                let tb_name = wide_null("TaskbarCreated");
                let tb_msg = RegisterWindowMessageW(tb_name.as_ptr());

                if let Ok(mut st) = tray_shared().lock() {
                    st.taskbar_created_msg = tb_msg;
                    st.h_icon = h_icon as usize;
                    let nid = make_nid(
                        hwnd,
                        h_icon,
                        &st.tooltip,
                        NIF_MESSAGE | NIF_ICON | NIF_TIP,
                    );
                    Shell_NotifyIconW(NIM_ADD, &nid);
                }

                SetTimer(hwnd, TIMER_MINIMIZE_ID, 80, ptr::null_mut());

                {
                    let (lock, cv) = &*ready_bg;
                    if let Ok(mut g) = lock.lock() {
                        *g = Some(Ok((hwnd as usize, owned_icon)));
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
                while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }

                if owned_icon != 0 {
                    DestroyIcon(owned_icon as *mut c_void);
                }
                if let Ok(mut st) = tray_shared().lock() {
                    st.sender = None;
                    st.notify_repaint = None;
                    st.h_icon = 0;
                    st.main_hwnd = 0;
                }
            })
            .map_err(|e| format!("failed to spawn tray thread: {e}"))?;

        let (lock, cv) = &*ready;
        let mut guard = lock.lock().map_err(|_| "tray startup poisoned".to_string())?;
        while guard.is_none() {
            let (g, timeout) = cv
                .wait_timeout(guard, Duration::from_secs(3))
                .map_err(|_| "tray startup wait error".to_string())?;
            guard = g;
            if timeout.timed_out() && guard.is_none() {
                return Err("timed out waiting for system tray startup".to_string());
            }
        }
        match guard.take().unwrap() {
            Ok((hwnd, owned_icon)) => Ok(Self {
                hwnd,
                owned_icon,
                handle: Some(handle),
            }),
            Err(e) => {
                let _ = handle.join();
                Err(e)
            }
        }
    }

    pub fn set_minimize_to_tray(&self, enabled: bool) {
        if let Ok(st) = tray_shared().lock() {
            st.minimize_enabled.store(enabled, Ordering::Relaxed);
        }
    }

    pub fn set_tooltip(&self, tip: &str) {
        if let Ok(mut st) = tray_shared().lock() {
            if st.tooltip == tip {
                return;
            }
            st.tooltip = tip.to_string();
        }
        if self.hwnd != 0 {
            unsafe { PostMessageW(self.hwnd as *mut c_void, WM_APP_TIP, 0, 0) };
        }
    }

    pub fn restore_window(&self) {
        if self.hwnd != 0 {
            unsafe { PostMessageW(self.hwnd as *mut c_void, WM_APP_RESTORE, 0, 0) };
        }
    }

    pub fn stop(&mut self) {
        if let Some(handle) = self.handle.take() {
            if self.hwnd != 0 {
                unsafe { PostMessageW(self.hwnd as *mut c_void, WM_APP_QUIT, 0, 0) };
            }
            let _ = handle.join();
            self.hwnd = 0;
            self.owned_icon = 0;
        }
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notify_icon_data_x64_size() {
        assert_eq!(std::mem::size_of::<NOTIFYICONDATAW>(), 976);
    }
}
