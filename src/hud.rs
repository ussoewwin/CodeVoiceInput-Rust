#![allow(clippy::upper_case_acronyms)]

//! Lightweight always-on-top, non-focus-stealing floating status HUD (pure Win32 GDI).

use std::ffi::c_void;
use std::ptr;
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::Duration;

const HUD_W: i32 = 396;
const HUD_H: i32 = 54;
const BOTTOM_MARGIN: i32 = 36;

const WS_POPUP: u32 = 0x8000_0000;
const WS_EX_TOPMOST: u32 = 0x0000_0008;
const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;
const WS_EX_LAYERED: u32 = 0x0008_0000;
const WS_EX_NOACTIVATE: u32 = 0x0800_0000;

const SW_HIDE: i32 = 0;
const SW_SHOWNOACTIVATE: i32 = 4;
const SWP_NOACTIVATE: u32 = 0x0010;
const SWP_NOOWNERZORDER: u32 = 0x0200;
const HWND_TOPMOST: isize = -1;
const LWA_ALPHA: u32 = 2;
const SPI_GETWORKAREA: u32 = 0x0030;

const WM_DESTROY: u32 = 0x0002;
const WM_PAINT: u32 = 0x000F;
const WM_ERASEBKGND: u32 = 0x0014;
const WM_TIMER: u32 = 0x0113;
const WM_APP_UPDATE: u32 = 0x8001;
const WM_APP_CLOSE: u32 = 0x8002;
const TIMER_HIDE_ID: usize = 1;

const TRANSPARENT_BK: i32 = 1;
const DT_LEFT: u32 = 0x0000;
const DT_RIGHT: u32 = 0x0002;
const DT_VCENTER: u32 = 0x0004;
const DT_SINGLELINE: u32 = 0x0020;
const DT_END_ELLIPSIS: u32 = 0x8000;
const FW_SEMIBOLD: i32 = 600;
const FW_NORMAL: i32 = 400;
const DEFAULT_CHARSET: u32 = 1;
const PS_SOLID: i32 = 0;
const NULL_BRUSH: i32 = 5;

const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RECT {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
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
struct PAINTSTRUCT {
    hdc: *mut c_void,
    f_erase: i32,
    rc_paint: RECT,
    f_restore: i32,
    f_inc_update: i32,
    rgb_reserved: [u8; 32],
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
    fn CreateWindowExW(
        dw_ex_style: u32,
        lp_class_name: *const u16,
        lp_window_name: *const u16,
        dw_style: u32,
        x: i32,
        y: i32,
        n_width: i32,
        n_height: i32,
        h_wnd_parent: *mut c_void,
        h_menu: *mut c_void,
        h_instance: *mut c_void,
        lp_param: *mut c_void,
    ) -> *mut c_void;
    fn DestroyWindow(hwnd: *mut c_void) -> i32;
    fn DefWindowProcW(hwnd: *mut c_void, msg: u32, w_param: usize, l_param: isize) -> isize;
    fn ShowWindow(hwnd: *mut c_void, n_cmd_show: i32) -> i32;
    fn SetWindowPos(
        hwnd: *mut c_void,
        hwnd_insert_after: isize,
        x: i32,
        y: i32,
        cx: i32,
        cy: i32,
        u_flags: u32,
    ) -> i32;
    fn SetLayeredWindowAttributes(hwnd: *mut c_void, cr_key: u32, b_alpha: u8, dw_flags: u32) -> i32;
    fn SetWindowRgn(hwnd: *mut c_void, h_rgn: *mut c_void, b_redraw: i32) -> i32;
    fn InvalidateRect(hwnd: *mut c_void, lp_rect: *const RECT, b_erase: i32) -> i32;
    fn BeginPaint(hwnd: *mut c_void, lp_paint: *mut PAINTSTRUCT) -> *mut c_void;
    fn EndPaint(hwnd: *mut c_void, lp_paint: *const PAINTSTRUCT) -> i32;
    fn GetMessageW(lp_msg: *mut MSG, hwnd: *mut c_void, min: u32, max: u32) -> i32;
    fn TranslateMessage(lp_msg: *const MSG) -> i32;
    fn DispatchMessageW(lp_msg: *const MSG) -> isize;
    fn PostMessageW(hwnd: *mut c_void, msg: u32, w_param: usize, l_param: isize) -> i32;
    fn PostQuitMessage(n_exit_code: i32);
    fn SetTimer(hwnd: *mut c_void, n_id_event: usize, u_elapse: u32, lp_timer_func: *mut c_void) -> usize;
    fn KillTimer(hwnd: *mut c_void, u_id_event: usize) -> i32;
    fn FillRect(hdc: *mut c_void, lprc: *const RECT, hbr: *mut c_void) -> i32;
    fn DrawTextW(hdc: *mut c_void, lpch_text: *const u16, cch_text: i32, lprc: *mut RECT, format: u32) -> i32;
    fn SystemParametersInfoW(ui_action: u32, ui_param: u32, pv_param: *mut c_void, f_win_ini: u32) -> i32;
}

#[link(name = "gdi32")]
extern "system" {
    fn CreateRoundRectRgn(x1: i32, y1: i32, x2: i32, y2: i32, w: i32, h: i32) -> *mut c_void;
    fn CreateSolidBrush(color: u32) -> *mut c_void;
    fn CreatePen(style: i32, width: i32, color: u32) -> *mut c_void;
    fn SelectObject(hdc: *mut c_void, h: *mut c_void) -> *mut c_void;
    fn DeleteObject(ho: *mut c_void) -> i32;
    fn GetStockObject(i: i32) -> *mut c_void;
    fn RoundRect(hdc: *mut c_void, left: i32, top: i32, right: i32, bottom: i32, width: i32, height: i32) -> i32;
    fn Ellipse(hdc: *mut c_void, left: i32, top: i32, right: i32, bottom: i32) -> i32;
    fn SetBkMode(hdc: *mut c_void, mode: i32) -> i32;
    fn SetTextColor(hdc: *mut c_void, color: u32) -> u32;
    fn CreateFontW(
        c_height: i32,
        c_width: i32,
        c_escapement: i32,
        c_orientation: i32,
        c_weight: i32,
        b_italic: u32,
        b_underline: u32,
        b_strike_out: u32,
        i_char_set: u32,
        i_out_precision: u32,
        i_clip_precision: u32,
        i_quality: u32,
        i_pitch_and_family: u32,
        psz_face_name: *const u16,
    ) -> *mut c_void;
    fn CreateCompatibleDC(hdc: *mut c_void) -> *mut c_void;
    fn CreateCompatibleBitmap(hdc: *mut c_void, cx: i32, cy: i32) -> *mut c_void;
    fn DeleteDC(hdc: *mut c_void) -> i32;
    fn BitBlt(
        hdc: *mut c_void,
        x: i32,
        y: i32,
        cx: i32,
        cy: i32,
        hdc_src: *mut c_void,
        x1: i32,
        y1: i32,
        rop: u32,
    ) -> i32;
}

const SRCCOPY: u32 = 0x00CC_0020;

#[derive(Debug, Clone)]
pub enum HudState {
    Hidden,
    Recording {
        rms: f32,
        elapsed_sec: f32,
        hint: String,
    },
    Transcribing,
    Done {
        preview: String,
    },
    Notice {
        text: String,
        is_error: bool,
    },
}

fn hud_state_store() -> &'static Mutex<HudState> {
    static STORE: OnceLock<Mutex<HudState>> = OnceLock::new();
    STORE.get_or_init(|| Mutex::new(HudState::Hidden))
}

fn to_wide_null(s: &str) -> Vec<u16> {
    let mut v: Vec<u16> = s.encode_utf16().collect();
    v.push(0);
    v
}

fn calc_position() -> (i32, i32) {
    let mut wa = RECT { left: 0, top: 0, right: 1920, bottom: 1040 };
    unsafe {
        SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut wa as *mut RECT as *mut c_void, 0);
    }
    let x = wa.left + ((wa.right - wa.left) - HUD_W) / 2;
    let y = (wa.bottom - HUD_H - BOTTOM_MARGIN).max(wa.top + 16);
    (x, y)
}

unsafe fn draw_hud(hdc_win: *mut c_void, state: &HudState) {
    let mem_dc = CreateCompatibleDC(hdc_win);
    let bmp = CreateCompatibleBitmap(hdc_win, HUD_W, HUD_H);
    let old_bmp = SelectObject(mem_dc, bmp);

    let bg = rgb(20, 24, 32);
    let bg_brush = CreateSolidBrush(bg);
    let full = RECT { left: 0, top: 0, right: HUD_W, bottom: HUD_H };
    FillRect(mem_dc, &full, bg_brush);
    DeleteObject(bg_brush);

    let border_color = match state {
        HudState::Recording { .. } => rgb(235, 87, 87),
        HudState::Transcribing => rgb(242, 179, 56),
        HudState::Done { .. } => rgb(46, 204, 113),
        HudState::Notice { is_error: true, .. } => rgb(235, 87, 87),
        HudState::Notice { is_error: false, .. } => rgb(242, 179, 56),
        HudState::Hidden => rgb(64, 72, 86),
    };

    let pen = CreatePen(PS_SOLID, 2, border_color);
    let old_pen = SelectObject(mem_dc, pen);
    let old_brush = SelectObject(mem_dc, GetStockObject(NULL_BRUSH));
    RoundRect(mem_dc, 1, 1, HUD_W - 1, HUD_H - 1, 22, 22);
    SelectObject(mem_dc, old_brush);
    SelectObject(mem_dc, old_pen);
    DeleteObject(pen);

    SetBkMode(mem_dc, TRANSPARENT_BK);
    let face = to_wide_null("Yu Gothic UI");
    let font_main = CreateFontW(-16, 0, 0, 0, FW_SEMIBOLD, 0, 0, 0, DEFAULT_CHARSET, 0, 0, 0, 0, face.as_ptr());
    let font_sub = CreateFontW(-13, 0, 0, 0, FW_NORMAL, 0, 0, 0, DEFAULT_CHARSET, 0, 0, 0, 0, face.as_ptr());

    match state {
        HudState::Recording { rms, elapsed_sec, hint } => {
            // Red dot
            let dot_br = CreateSolidBrush(rgb(235, 87, 87));
            let dot_pen = CreatePen(PS_SOLID, 1, rgb(235, 87, 87));
            let op = SelectObject(mem_dc, dot_pen);
            let ob = SelectObject(mem_dc, dot_br);
            Ellipse(mem_dc, 16, 20, 30, 34);
            SelectObject(mem_dc, ob);
            SelectObject(mem_dc, op);
            DeleteObject(dot_br);
            DeleteObject(dot_pen);

            let old_f = SelectObject(mem_dc, font_main);
            SetTextColor(mem_dc, rgb(245, 247, 250));
            let label = to_wide_null(&format!("録音中 {:>4.1}s", elapsed_sec));
            let mut rc = RECT { left: 38, top: 8, right: 158, bottom: 46 };
            DrawTextW(mem_dc, label.as_ptr(), -1, &mut rc, DT_LEFT | DT_VCENTER | DT_SINGLELINE);

            // Live volume bar
            let bar_x = 160;
            let bar_w = 136;
            let bar_rc = RECT { left: bar_x, top: 22, right: bar_x + bar_w, bottom: 32 };
            let track_br = CreateSolidBrush(rgb(42, 48, 62));
            FillRect(mem_dc, &bar_rc, track_br);
            DeleteObject(track_br);

            let level = (rms * 14.0).clamp(0.03, 1.0);
            let fill_w = (bar_w as f32 * level) as i32;
            let fill_color = if level > 0.72 {
                rgb(242, 179, 56)
            } else {
                rgb(235, 87, 87)
            };
            let fill_rc = RECT { left: bar_x, top: 22, right: bar_x + fill_w.max(3), bottom: 32 };
            let fill_br = CreateSolidBrush(fill_color);
            FillRect(mem_dc, &fill_rc, fill_br);
            DeleteObject(fill_br);

            SelectObject(mem_dc, font_sub);
            SetTextColor(mem_dc, rgb(175, 184, 198));
            let h_txt = to_wide_null(hint);
            let mut h_rc = RECT { left: 300, top: 8, right: HUD_W - 14, bottom: 46 };
            DrawTextW(mem_dc, h_txt.as_ptr(), -1, &mut h_rc, DT_RIGHT | DT_VCENTER | DT_SINGLELINE);
            SelectObject(mem_dc, old_f);
        }
        HudState::Transcribing => {
            let dot_br = CreateSolidBrush(rgb(242, 179, 56));
            let dot_pen = CreatePen(PS_SOLID, 1, rgb(242, 179, 56));
            let op = SelectObject(mem_dc, dot_pen);
            let ob = SelectObject(mem_dc, dot_br);
            Ellipse(mem_dc, 18, 20, 32, 34);
            SelectObject(mem_dc, ob);
            SelectObject(mem_dc, op);
            DeleteObject(dot_br);
            DeleteObject(dot_pen);

            let old_f = SelectObject(mem_dc, font_main);
            SetTextColor(mem_dc, rgb(255, 224, 150));
            let label = to_wide_null("GPU 変換中... (FlashAttention)");
            let mut rc = RECT { left: 42, top: 8, right: HUD_W - 16, bottom: 46 };
            DrawTextW(mem_dc, label.as_ptr(), -1, &mut rc, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
            SelectObject(mem_dc, old_f);
        }
        HudState::Done { preview } => {
            let old_f = SelectObject(mem_dc, font_main);
            SetTextColor(mem_dc, rgb(110, 231, 183));
            let label = to_wide_null(&format!("✓ {}", preview));
            let mut rc = RECT { left: 18, top: 8, right: HUD_W - 16, bottom: 46 };
            DrawTextW(mem_dc, label.as_ptr(), -1, &mut rc, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
            SelectObject(mem_dc, old_f);
        }
        HudState::Notice { text, is_error } => {
            let old_f = SelectObject(mem_dc, font_main);
            SetTextColor(
                mem_dc,
                if *is_error { rgb(255, 160, 160) } else { rgb(255, 224, 150) },
            );
            let label = to_wide_null(text);
            let mut rc = RECT { left: 18, top: 8, right: HUD_W - 16, bottom: 46 };
            DrawTextW(mem_dc, label.as_ptr(), -1, &mut rc, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
            SelectObject(mem_dc, old_f);
        }
        HudState::Hidden => {}
    }

    DeleteObject(font_main);
    DeleteObject(font_sub);

    BitBlt(hdc_win, 0, 0, HUD_W, HUD_H, mem_dc, 0, 0, SRCCOPY);
    SelectObject(mem_dc, old_bmp);
    DeleteObject(bmp);
    DeleteDC(mem_dc);
}

unsafe extern "system" fn hud_wnd_proc(hwnd: *mut c_void, msg: u32, w_param: usize, l_param: isize) -> isize {
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps = PAINTSTRUCT {
                hdc: ptr::null_mut(),
                f_erase: 0,
                rc_paint: RECT { left: 0, top: 0, right: 0, bottom: 0 },
                f_restore: 0,
                f_inc_update: 0,
                rgb_reserved: [0; 32],
            };
            let hdc = BeginPaint(hwnd, &mut ps);
            if !hdc.is_null() {
                if let Ok(st) = hud_state_store().lock() {
                    draw_hud(hdc, &st);
                }
            }
            EndPaint(hwnd, &ps);
            0
        }
        WM_APP_UPDATE => {
            KillTimer(hwnd, TIMER_HIDE_ID);
            let snapshot = hud_state_store().lock().map(|s| s.clone()).unwrap_or(HudState::Hidden);
            match snapshot {
                HudState::Hidden => {
                    ShowWindow(hwnd, SW_HIDE);
                }
                HudState::Done { .. } => {
                    let (x, y) = calc_position();
                    SetWindowPos(hwnd, HWND_TOPMOST, x, y, HUD_W, HUD_H, SWP_NOACTIVATE | SWP_NOOWNERZORDER);
                    ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                    InvalidateRect(hwnd, ptr::null(), 0);
                    SetTimer(hwnd, TIMER_HIDE_ID, 1600, ptr::null_mut());
                }
                HudState::Notice { .. } => {
                    let (x, y) = calc_position();
                    SetWindowPos(hwnd, HWND_TOPMOST, x, y, HUD_W, HUD_H, SWP_NOACTIVATE | SWP_NOOWNERZORDER);
                    ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                    InvalidateRect(hwnd, ptr::null(), 0);
                    SetTimer(hwnd, TIMER_HIDE_ID, 2200, ptr::null_mut());
                }
                _ => {
                    let (x, y) = calc_position();
                    SetWindowPos(hwnd, HWND_TOPMOST, x, y, HUD_W, HUD_H, SWP_NOACTIVATE | SWP_NOOWNERZORDER);
                    ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                    InvalidateRect(hwnd, ptr::null(), 0);
                }
            }
            0
        }
        WM_TIMER => {
            if w_param == TIMER_HIDE_ID {
                KillTimer(hwnd, TIMER_HIDE_ID);
                if let Ok(mut st) = hud_state_store().lock() {
                    *st = HudState::Hidden;
                }
                ShowWindow(hwnd, SW_HIDE);
            }
            0
        }
        WM_APP_CLOSE => {
            KillTimer(hwnd, TIMER_HIDE_ID);
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, w_param, l_param),
    }
}

pub struct FloatingHud {
    hwnd: usize,
    handle: Option<JoinHandle<()>>,
}

impl FloatingHud {
    pub fn start() -> Result<Self, String> {
        let ready = Arc::new((Mutex::new(Option::<Result<usize, String>>::None), Condvar::new()));
        let ready_bg = Arc::clone(&ready);

        let handle = thread::Builder::new()
            .name("FloatingHud".into())
            .spawn(move || unsafe {
                let hinst = GetModuleHandleW(ptr::null());
                let class_name = to_wide_null("CodeVoiceInputHudClass");
                let wc = WNDCLASSEXW {
                    cb_size: std::mem::size_of::<WNDCLASSEXW>() as u32,
                    style: 0,
                    lpfn_wnd_proc: Some(hud_wnd_proc),
                    cb_cls_extra: 0,
                    cb_wnd_extra: 0,
                    h_instance: hinst,
                    h_icon: ptr::null_mut(),
                    h_cursor: ptr::null_mut(),
                    hbr_background: ptr::null_mut(),
                    lpsz_menu_name: ptr::null(),
                    lpsz_class_name: class_name.as_ptr(),
                    h_icon_sm: ptr::null_mut(),
                };
                // RegisterClassExW returns 0 if already registered in this process, which is OK.
                let _ = RegisterClassExW(&wc);

                let (x, y) = calc_position();
                let title = to_wide_null("CodeVoiceInput HUD");
                let hwnd = CreateWindowExW(
                    WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED,
                    class_name.as_ptr(),
                    title.as_ptr(),
                    WS_POPUP,
                    x,
                    y,
                    HUD_W,
                    HUD_H,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    hinst,
                    ptr::null_mut(),
                );
                if hwnd.is_null() {
                    let (lk, cv) = &*ready_bg;
                    if let Ok(mut g) = lk.lock() {
                        *g = Some(Err("CreateWindowExW failed for HUD".to_string()));
                        cv.notify_all();
                    }
                    return;
                }

                SetLayeredWindowAttributes(hwnd, 0, 238, LWA_ALPHA);
                let rgn = CreateRoundRectRgn(0, 0, HUD_W + 1, HUD_H + 1, 22, 22);
                if !rgn.is_null() {
                    SetWindowRgn(hwnd, rgn, 1);
                }

                let (lk, cv) = &*ready_bg;
                if let Ok(mut g) = lk.lock() {
                    *g = Some(Ok(hwnd as usize));
                    cv.notify_all();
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
            })
            .map_err(|e| format!("failed to spawn HUD thread: {e}"))?;

        let (lk, cv) = &*ready;
        let mut g = lk.lock().map_err(|_| "HUD startup poisoned".to_string())?;
        while g.is_none() {
            let (ng, to) = cv
                .wait_timeout(g, Duration::from_secs(3))
                .map_err(|_| "HUD wait error".to_string())?;
            g = ng;
            if to.timed_out() && g.is_none() {
                return Err("timed out waiting for HUD window".to_string());
            }
        }
        match g.take().unwrap() {
            Ok(hwnd) => Ok(Self { hwnd, handle: Some(handle) }),
            Err(e) => {
                let _ = handle.join();
                Err(e)
            }
        }
    }

    pub fn update(&self, state: HudState) {
        if self.hwnd == 0 {
            return;
        }
        if let Ok(mut st) = hud_state_store().lock() {
            *st = state;
        }
        unsafe {
            PostMessageW(self.hwnd as *mut c_void, WM_APP_UPDATE, 0, 0);
        }
    }

    pub fn hide(&self) {
        self.update(HudState::Hidden);
    }

    pub fn stop(&mut self) {
        if let Some(handle) = self.handle.take() {
            if self.hwnd != 0 {
                unsafe {
                    PostMessageW(self.hwnd as *mut c_void, WM_APP_CLOSE, 0, 0);
                }
                self.hwnd = 0;
            }
            let _ = handle.join();
        }
    }
}

impl Drop for FloatingHud {
    fn drop(&mut self) {
        self.stop();
    }
}
