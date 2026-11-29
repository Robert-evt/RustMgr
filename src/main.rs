#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod canvas;
mod i18n;
mod ifeo;
mod png;
mod system;
mod theme;

use std::path::PathBuf;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::{
    GetDpiForSystem, GetDpiForWindow, SetProcessDpiAwarenessContext,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AdjustWindowRectEx, CreateIconFromResourceEx, CreateWindowExW, DefWindowProcW,
    DispatchMessageW, GetClientRect, GetMessageW, GetWindowLongPtrW, KillTimer, LoadCursorW,
    PostQuitMessage, RegisterClassExW, SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    TranslateMessage, CS_HREDRAW, CS_VREDRAW, CW_USEDEFAULT, GWLP_USERDATA, HICON, HWND_BOTTOM,
    HWND_NOTOPMOST, HWND_TOPMOST, IDC_ARROW, LR_DEFAULTCOLOR, MSG, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SW_SHOW, SW_SHOWNOACTIVATE, WM_CHAR, WM_DESTROY, WM_ERASEBKGND, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT, WM_RBUTTONDOWN, WM_SIZE, WM_TIMER,
    WNDCLASSEXW, WS_OVERLAPPEDWINDOW,
};

use app::{ActiveTab, PerfSection, TaskmgrCraftApp};
use canvas::Canvas;
use theme::AppTheme;

const TIMER_UI: usize = 1;
const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;

struct HostState {
    app: TaskmgrCraftApp,
    canvas: Canvas,
    screenshot_path: Option<PathBuf>,
    screenshot_frames: u32,
}

const ICON_PNG_256: &[u8] = include_bytes!("../assets/icon-256.png");
const ICON_PNG_32: &[u8] = include_bytes!("../assets/icon-32.png");

fn load_embedded_icon(png_bytes: &[u8], size: i32) -> HICON {
    unsafe {
        CreateIconFromResourceEx(
            png_bytes.as_ptr(),
            png_bytes.len() as u32,
            1,
            0x0003_0000,
            size,
            size,
            LR_DEFAULTCOLOR,
        )
    }
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn apply_dwm_theme(hwnd: HWND, theme: AppTheme) {
    let dark: i32 = if theme == AppTheme::Dark { 1 } else { 0 };
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark as *const _ as *const _,
            std::mem::size_of::<i32>() as u32,
        );
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();

    // Elevated IFEO registry helper flags (triggered via UAC "runas")
    if args.iter().any(|a| a.eq_ignore_ascii_case("--install-ifeo")) {
        match ifeo::install_ifeo_direct() {
            Ok(_) => std::process::exit(0),
            Err(e) => {
                eprintln!("RustMgr --install-ifeo error: {e}");
                std::process::exit(1);
            }
        }
    }
    if args.iter().any(|a| a.eq_ignore_ascii_case("--uninstall-ifeo")) {
        match ifeo::uninstall_ifeo_direct() {
            Ok(_) => std::process::exit(0),
            Err(e) => {
                eprintln!("RustMgr --uninstall-ifeo error: {e}");
                std::process::exit(1);
            }
        }
    }

    // Parse CLI arguments (also gracefully ignoring `C:\Windows\System32\taskmgr.exe` passed by IFEO)
    let mut screenshot_path: Option<PathBuf> = None;
    let mut initial_tab = ActiveTab::Processes;
    let mut initial_perf = PerfSection::Cpu;
    let mut initial_cores = false;
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == "--screenshot" {
            if let Some(p) = args.get(i + 1) {
                screenshot_path = Some(PathBuf::from(p));
                i += 2;
                continue;
            }
        } else if let Some(rest) = a.strip_prefix("--screenshot=") {
            screenshot_path = Some(PathBuf::from(rest));
        } else if a.eq_ignore_ascii_case("/Startup") || a.eq_ignore_ascii_case("--startup") {
            initial_tab = ActiveTab::Startup;
        } else if a.eq_ignore_ascii_case("--performance") {
            initial_tab = ActiveTab::Performance;
        } else if a.eq_ignore_ascii_case("--cpu-cores") {
            initial_tab = ActiveTab::Performance;
            initial_perf = PerfSection::Cpu;
            initial_cores = true;
        } else if a.eq_ignore_ascii_case("--gpu") {
            initial_tab = ActiveTab::Performance;
            initial_perf = PerfSection::Gpu;
        } else if a.eq_ignore_ascii_case("--settings") {
            initial_tab = ActiveTab::Settings;
        }
        i += 1;
    }

    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

        let hinstance = GetModuleHandleW(std::ptr::null());
        let h_icon = load_embedded_icon(ICON_PNG_256, 256);
        let h_icon_sm = load_embedded_icon(ICON_PNG_32, 32);
        let class_name = to_wide("RustMgrWindowClass");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: h_icon,
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: class_name.as_ptr(),
            hIconSm: h_icon_sm,
        };
        RegisterClassExW(&wc);

        let sys_dpi = GetDpiForSystem();
        let init_scale = if sys_dpi > 0 {
            (sys_dpi as f32 / 96.0).max(1.0) * 1.15
        } else {
            1.15
        };
        let init_w = (1240.0 * init_scale).round() as i32;
        let init_h = (780.0 * init_scale).round() as i32;
        let mut wr = RECT {
            left: 0,
            top: 0,
            right: init_w,
            bottom: init_h,
        };
        AdjustWindowRectEx(&mut wr, WS_OVERLAPPEDWINDOW, 0, 0);

        let title = to_wide("RustMgr");
        let hwnd = CreateWindowExW(
            0,
            class_name.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            wr.right - wr.left,
            wr.bottom - wr.top,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinstance,
            std::ptr::null(),
        );
        if hwnd.is_null() {
            return;
        }

        let win_dpi = GetDpiForWindow(hwnd);
        let scale = if win_dpi > 0 {
            (win_dpi as f32 / 96.0).max(1.0) * 1.15
        } else {
            init_scale
        };

        let screenshot_mode = screenshot_path.is_some();
        let mut app = TaskmgrCraftApp::new(initial_tab);
        app.perf_section = initial_perf;
        app.cpu_per_core_view = initial_cores;
        let host = Box::new(HostState {
            app,
            canvas: Canvas::new(init_w, init_h, scale),
            screenshot_path,
            screenshot_frames: 0,
        });
        let host_ptr = Box::into_raw(host);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, host_ptr as isize);

        apply_dwm_theme(hwnd, (*host_ptr).app.theme);

        if screenshot_mode {
            // Open without taking focus and behind other windows on Windows
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            SetWindowPos(
                hwnd,
                HWND_BOTTOM,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
            // 16ms timer drives 120 continuous rendered frames even while unfocused
            SetTimer(hwnd, TIMER_UI, 16, None);
        } else {
            ShowWindow(hwnd, SW_SHOW);
            SetTimer(hwnd, TIMER_UI, 100, None);
        }

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        KillTimer(hwnd, TIMER_UI);
        let _ = Box::from_raw(host_ptr);
    }
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut HostState;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let state = &mut *ptr;

    match msg {
        WM_ERASEBKGND => 1,
        WM_SIZE => {
            let mut rc: RECT = std::mem::zeroed();
            GetClientRect(hwnd, &mut rc);
            let w = (rc.right - rc.left).max(1);
            let h = (rc.bottom - rc.top).max(1);
            state.canvas.resize(w, h);
            InvalidateRect(hwnd, std::ptr::null(), 0);
            0
        }
        WM_TIMER => {
            if wparam == TIMER_UI {
                if let Some(shot_path) = state.screenshot_path.clone() {
                    state.screenshot_frames += 1;
                    // Refresh live metrics several times during warm-up so charts & CPU % are populated
                    if state.screenshot_frames % 20 == 0 && state.screenshot_frames < 115 {
                        state.app.tick_refresh(true);
                    }
                    state.app.render(&mut state.canvas);
                    InvalidateRect(hwnd, std::ptr::null(), 0);

                    if state.screenshot_frames >= 120 {
                        let _ = state.canvas.save_png(&shot_path);
                        PostQuitMessage(0);
                    }
                } else if state.app.tick_refresh(false) {
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                }
            }
            0
        }
        WM_MOUSEMOVE => {
            let x = (((lparam & 0xFFFF) as i16 as i32) as f32 / state.canvas.scale).round() as i32;
            let y = ((((lparam >> 16) & 0xFFFF) as i16 as i32) as f32 / state.canvas.scale).round() as i32;
            state.app.mouse_x = x;
            state.app.mouse_y = y;
            InvalidateRect(hwnd, std::ptr::null(), 0);
            0
        }
        WM_LBUTTONDOWN => {
            let x = (((lparam & 0xFFFF) as i16 as i32) as f32 / state.canvas.scale).round() as i32;
            let y = ((((lparam >> 16) & 0xFFFF) as i16 as i32) as f32 / state.canvas.scale).round() as i32;
            if state.app.on_left_click(x, y) {
                sync_window_flags(hwnd, state);
                InvalidateRect(hwnd, std::ptr::null(), 0);
            }
            0
        }
        WM_RBUTTONDOWN => {
            let x = (((lparam & 0xFFFF) as i16 as i32) as f32 / state.canvas.scale).round() as i32;
            let y = ((((lparam >> 16) & 0xFFFF) as i16 as i32) as f32 / state.canvas.scale).round() as i32;
            if state.app.on_right_click(hwnd, x, y) {
                InvalidateRect(hwnd, std::ptr::null(), 0);
            }
            0
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam >> 16) & 0xFFFF) as i16 as i32;
            state.app.on_scroll(delta / 2);
            InvalidateRect(hwnd, std::ptr::null(), 0);
            0
        }
        WM_CHAR => {
            if let Some(ch) = char::from_u32(wparam as u32) {
                if state.app.on_char(ch) {
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                }
            }
            0
        }
        WM_KEYDOWN => {
            if state.app.on_keydown(wparam as u32) {
                InvalidateRect(hwnd, std::ptr::null(), 0);
            }
            0
        }
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            let mut rc: RECT = std::mem::zeroed();
            GetClientRect(hwnd, &mut rc);
            let w = (rc.right - rc.left).max(1);
            let h = (rc.bottom - rc.top).max(1);
            state.canvas.resize(w, h);
            state.app.render(&mut state.canvas);
            state.canvas.present(hdc);
            EndPaint(hwnd, &ps);
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn sync_window_flags(hwnd: HWND, state: &mut HostState) {
    if state.app.theme_changed {
        state.app.theme_changed = false;
        apply_dwm_theme(hwnd, state.app.theme);
    }
    if state.app.top_most_changed {
        state.app.top_most_changed = false;
        if state.screenshot_path.is_none() {
            let insert = if state.app.always_on_top {
                HWND_TOPMOST
            } else {
                HWND_NOTOPMOST
            };
            unsafe {
                SetWindowPos(hwnd, insert, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
            }
        }
    }
}
