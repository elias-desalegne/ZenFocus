use crate::config::{parse_hex_colorref, DimMode, MultiMonitorMode, ZenConfig};
use serde::Serialize;
use std::sync::{Arc, Mutex, OnceLock};
use tauri::{AppHandle, Emitter};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MonitorInfo {
    pub index: usize,
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
    pub is_primary: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunningAppInfo {
    pub exe_name: String,
    pub title: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeStatus {
    pub active: bool,
    pub state_label: String,
    pub active_exe: String,
    pub active_title: String,
    pub taskbar_detected: bool,
    pub monitors: Vec<MonitorInfo>,
}

impl Default for RuntimeStatus {
    fn default() -> Self {
        Self {
            active: false,
            state_label: "Initializing".to_string(),
            active_exe: String::new(),
            active_title: String::new(),
            taskbar_detected: false,
            monitors: Vec::new(),
        }
    }
}

#[cfg(target_os = "windows")]
mod win_impl {
    use super::*;
    use std::collections::HashSet;
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::time::Instant;
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{BOOL, COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::Graphics::Dwm::{
        DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
    };
    use windows::Win32::Graphics::Gdi::{
        CombineRgn, CreateRectRgn, CreateRoundRectRgn, CreateSolidBrush, DeleteObject,
        EnumDisplayMonitors, GetMonitorInfoW, MonitorFromWindow, SetWindowRgn, HDC, HMONITOR,
        HRGN, MONITORINFO, MONITOR_DEFAULTTONEAREST, RGN_DIFF,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Threading::{
        GetCurrentThreadId, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, EnumWindows,
        FindWindowW, GetClassNameW, GetForegroundWindow, GetMessageW, GetWindowLongW,
        GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindow,
        IsWindowVisible, IsZoomed, KillTimer, PostThreadMessageW, RegisterClassExW,
        SetLayeredWindowAttributes, SetTimer, SetWindowPos,
        ShowWindow, TranslateMessage, GWL_EXSTYLE, GWL_STYLE, HWND_BOTTOM, HWND_TOP,
        HWND_TOPMOST, LWA_ALPHA, MONITORINFOF_PRIMARY, MSG, SWP_NOACTIVATE, SWP_NOMOVE,
        SWP_NOSIZE, SWP_SHOWWINDOW, SW_HIDE, SW_SHOWNOACTIVATE, WINEVENT_OUTOFCONTEXT,
        WINEVENT_SKIPOWNPROCESS, WM_APP, WM_HOTKEY, WM_TIMER, WNDCLASSEXW, WS_CAPTION,
        WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
        WS_POPUP, WS_THICKFRAME,
    };

    const WM_ZEN_REFRESH: u32 = WM_APP + 1;
    const WM_ZEN_TOGGLE: u32 = WM_APP + 2;
    const WM_ZEN_QUIT: u32 = WM_APP + 3;

    const HOTKEY_WIN_SHIFT_Z: i32 = 1;
    const HOTKEY_CTRL_ALT_Z: i32 = 2;

    const EVENT_SYSTEM_FOREGROUND: u32 = 0x0003;
    const EVENT_SYSTEM_MOVESIZEEND: u32 = 0x000B;
    const EVENT_SYSTEM_MINIMIZESTART: u32 = 0x0016;
    const EVENT_SYSTEM_MINIMIZEEND: u32 = 0x0017;
    const EVENT_OBJECT_LOCATIONCHANGE: u32 = 0x800B;
    const OBJID_WINDOW: i32 = 0;

    struct OverlayWindow {
        hwnd: HWND,
        monitor: HMONITOR,
        rect: RECT,
        is_primary: bool,
        current_alpha: u8,
        target_alpha: u8,
    }

    struct EngineShared {
        config: ZenConfig,
        status: RuntimeStatus,
        thread_id: u32,
        app_handle: Option<AppHandle>,
    }

    static SHARED: OnceLock<Arc<Mutex<EngineShared>>> = OnceLock::new();

    fn shared() -> &'static Arc<Mutex<EngineShared>> {
        SHARED.get_or_init(|| {
            Arc::new(Mutex::new(EngineShared {
                config: ZenConfig::default(),
                status: RuntimeStatus::default(),
                thread_id: 0,
                app_handle: None,
            }))
        })
    }

    thread_local! {
        static OVERLAYS: std::cell::RefCell<Vec<OverlayWindow>> = const { std::cell::RefCell::new(Vec::new()) };
        static BRUSH_COLOR: std::cell::Cell<u32> = const { std::cell::Cell::new(0x000D0806) };
        static LAST_MOVE_TICK: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
        static FADE_TIMER_ID: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
        static WATCHDOG_TIMER_ID: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    #[derive(Clone)]
    struct EnumMonItem {
        hmon: HMONITOR,
        rect: RECT,
        is_primary: bool,
    }

    unsafe extern "system" fn enum_monitors_proc(
        hmon: HMONITOR,
        _hdc: HDC,
        _rect: *mut RECT,
        lparam: LPARAM,
    ) -> BOOL {
        let list = &mut *(lparam.0 as *mut Vec<EnumMonItem>);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmon, &mut info).as_bool() {
            list.push(EnumMonItem {
                hmon,
                rect: info.rcMonitor,
                is_primary: (info.dwFlags & MONITORINFOF_PRIMARY) != 0,
            });
        }
        BOOL(1)
    }

    fn query_monitors() -> Vec<EnumMonItem> {
        let mut list = Vec::new();
        unsafe {
            let _ = EnumDisplayMonitors(
                HDC::default(),
                None,
                Some(enum_monitors_proc),
                LPARAM(&mut list as *mut Vec<EnumMonItem> as isize),
            );
        }
        list
    }

    unsafe extern "system" fn overlay_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        const WM_ERASEBKGND: u32 = 0x0014;
        if msg == WM_ERASEBKGND {
            let mut rc = RECT::default();
            if windows::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut rc).is_ok() {
                let color = BRUSH_COLOR.with(|c| c.get());
                let brush = CreateSolidBrush(COLORREF(color));
                let _ = windows::Win32::Graphics::Gdi::FillRect(HDC(wparam.0 as isize), &rc, brush);
                let _ = DeleteObject(brush);
                return LRESULT(1);
            }
        }
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }

    unsafe fn create_overlay_hwnd(rect: RECT, colorref: u32) -> Option<HWND> {
        let hinstance = GetModuleHandleW(None).ok()?;
        let class_name = w!("ZenFocusOverlayClass");
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(overlay_wnd_proc),
            hInstance: hinstance.into(),
            hbrBackground: CreateSolidBrush(COLORREF(colorref)),
            lpszClassName: class_name,
            ..Default::default()
        };
        RegisterClassExW(&wc);

        let ex_style = WS_EX_LAYERED
            | WS_EX_TRANSPARENT
            | WS_EX_TOOLWINDOW
            | WS_EX_NOACTIVATE
            | WS_EX_TOPMOST;

        let hwnd = CreateWindowExW(
            ex_style,
            class_name,
            w!("ZenFocusDimmer"),
            WS_POPUP,
            rect.left,
            rect.top,
            rect.right - rect.left,
            rect.bottom - rect.top,
            None,
            None,
            hinstance,
            None,
        );
        if hwnd.0 == 0 {
            return None;
        }

        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 0, LWA_ALPHA);
        Some(hwnd)
    }

    unsafe fn sync_overlay_windows(colorref: u32) -> Vec<MonitorInfo> {
        let monitors = query_monitors();
        let mut mon_infos = Vec::with_capacity(monitors.len());
        for (i, m) in monitors.iter().enumerate() {
            mon_infos.push(MonitorInfo {
                index: i + 1,
                left: m.rect.left,
                top: m.rect.top,
                width: m.rect.right - m.rect.left,
                height: m.rect.bottom - m.rect.top,
                is_primary: m.is_primary,
            });
        }

        OVERLAYS.with(|cell| {
            let mut overlays = cell.borrow_mut();
            let same_layout = overlays.len() == monitors.len()
                && overlays.iter().zip(monitors.iter()).all(|(o, m)| {
                    o.monitor == m.hmon
                        && o.rect.left == m.rect.left
                        && o.rect.top == m.rect.top
                        && o.rect.right == m.rect.right
                        && o.rect.bottom == m.rect.bottom
                });

            let old_color = BRUSH_COLOR.with(|c| c.get());
            let color_changed = old_color != colorref;

            if !same_layout || color_changed {
                for o in overlays.drain(..) {
                    if IsWindow(o.hwnd).as_bool() {
                        let _ = DestroyWindow(o.hwnd);
                    }
                }
                BRUSH_COLOR.with(|c| c.set(colorref));
                for m in &monitors {
                    if let Some(hwnd) = create_overlay_hwnd(m.rect, colorref) {
                        overlays.push(OverlayWindow {
                            hwnd,
                            monitor: m.hmon,
                            rect: m.rect,
                            is_primary: m.is_primary,
                            current_alpha: 0,
                            target_alpha: 0,
                        });
                    }
                }
            }
        });

        mon_infos
    }

    unsafe fn get_window_class(hwnd: HWND) -> String {
        let mut buf = [0u16; 128];
        let len = GetClassNameW(hwnd, &mut buf);
        if len > 0 {
            String::from_utf16_lossy(&buf[..len as usize])
        } else {
            String::new()
        }
    }

    unsafe fn get_window_title(hwnd: HWND) -> String {
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; (len + 1) as usize];
        let copied = GetWindowTextW(hwnd, &mut buf);
        if copied > 0 {
            String::from_utf16_lossy(&buf[..copied as usize])
        } else {
            String::new()
        }
    }

    unsafe fn get_window_exe_name(hwnd: HWND) -> String {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return String::new();
        }
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return String::new();
        };
        let mut buf = [0u16; 520];
        let mut size = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(buf.as_mut_ptr()),
            &mut size,
        )
        .is_ok();
        let _ = windows::Win32::Foundation::CloseHandle(handle);
        if ok && size > 0 {
            let full = String::from_utf16_lossy(&buf[..size as usize]);
            full.rsplit('\\').next().unwrap_or(&full).to_lowercase()
        } else {
            String::new()
        }
    }

    unsafe fn get_extended_frame_bounds(hwnd: HWND) -> RECT {
        let mut rect = RECT::default();
        let hr = DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut rect as *mut RECT as *mut c_void,
            size_of::<RECT>() as u32,
        );
        if hr.is_ok() && rect.right > rect.left && rect.bottom > rect.top {
            rect
        } else {
            let mut wr = RECT::default();
            let _ = windows::Win32::UI::WindowsAndMessaging::GetWindowRect(hwnd, &mut wr);
            wr
        }
    }

    unsafe fn set_overlay_topmost_band(hwnd: HWND, topmost: bool) {
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE);
        let is_topmost = (ex & WS_EX_TOPMOST.0 as i32) != 0;
        if is_topmost != topmost {
            let insert_after = if topmost {
                HWND_TOPMOST
            } else {
                windows::Win32::UI::WindowsAndMessaging::HWND_NOTOPMOST
            };
            let _ = SetWindowPos(
                hwnd,
                insert_after,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }

    unsafe fn is_window_cloaked(hwnd: HWND) -> bool {
        let mut cloaked: u32 = 0;
        let hr = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut u32 as *mut c_void,
            size_of::<u32>() as u32,
        );
        hr.is_ok() && cloaked != 0
    }

    fn rect_area(r: RECT) -> i64 {
        ((r.right - r.left).max(0) as i64) * ((r.bottom - r.top).max(0) as i64)
    }

    fn rect_intersection_area(a: RECT, b: RECT) -> i64 {
        let ix = (a.right.min(b.right) - a.left.max(b.left)).max(0) as i64;
        let iy = (a.bottom.min(b.bottom) - a.top.max(b.top)).max(0) as i64;
        ix * iy
    }

    fn rects_are_split_adjacent(a: RECT, b: RECT) -> bool {
        let inter = rect_intersection_area(a, b);
        let min_area = rect_area(a).min(rect_area(b));
        if min_area <= 0 {
            return false;
        }
        // Must be largely non-overlapping (allow small DWM shadow/snap overlap)
        if inter * 50 > min_area {
            return false;
        }

        let aw = (a.right - a.left).max(1);
        let ah = (a.bottom - a.top).max(1);
        let bw = (b.right - b.left).max(1);
        let bh = (b.bottom - b.top).max(1);

        let v_overlap = (a.bottom.min(b.bottom) - a.top.max(b.top)).max(0);
        let h_overlap = (a.right.min(b.right) - a.left.max(b.left)).max(0);

        let side_by_side = v_overlap * 10 >= ah.min(bh) * 6
            && ((a.left - b.right).abs() <= 28 || (b.left - a.right).abs() <= 28);
        let stacked = h_overlap * 10 >= aw.min(bw) * 6
            && ((a.top - b.bottom).abs() <= 28 || (b.top - a.bottom).abs() <= 28);

        side_by_side || stacked
    }

    unsafe fn collect_split_group(
        fg: HWND,
        fg_rect: RECT,
        active_mon: HMONITOR,
        mon_work: RECT,
        corner_radius: i32,
    ) -> Vec<(RECT, i32)> {
        let fg_radius = if !IsZoomed(fg).as_bool() && corner_radius > 0 {
            let dpi = GetDpiForWindow(fg);
            let scale = if dpi > 0 { dpi as f32 / 96.0 } else { 1.0 };
            (corner_radius as f32 * scale).round() as i32
        } else {
            0
        };

        let single = vec![(fg_rect, fg_radius)];
        if IsZoomed(fg).as_bool() {
            return single;
        }
        let work_area = rect_area(mon_work);
        if work_area <= 0 || rect_area(fg_rect) * 100 >= work_area * 85 {
            return single;
        }

        struct Cand {
            rect: RECT,
            radius: i32,
        }
        struct EnumCtx {
            fg: HWND,
            active_mon: HMONITOR,
            corner_radius: i32,
            cands: Vec<Cand>,
        }

        unsafe extern "system" fn enum_split_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let ctx = &mut *(lparam.0 as *mut EnumCtx);
            if hwnd == ctx.fg || !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
                return BOOL(1);
            }
            let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            if (ex & WS_EX_TOOLWINDOW.0) != 0 {
                return BOOL(1);
            }
            if is_window_cloaked(hwnd) {
                return BOOL(1);
            }
            let cls = get_window_class(hwnd);
            if cls == "Progman"
                || cls == "WorkerW"
                || cls == "Shell_TrayWnd"
                || cls == "NotifyIconOverflowWindow"
                || cls == "TaskListThumbnailWnd"
                || cls == "ZenFocusOverlayClass"
            {
                return BOOL(1);
            }
            let exe = get_window_exe_name(hwnd);
            if exe == "zenfocus.exe" && get_window_title(hwnd).is_empty() {
                return BOOL(1);
            }
            let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            if mon != ctx.active_mon {
                return BOOL(1);
            }
            let rect = get_extended_frame_bounds(hwnd);
            if rect.right - rect.left < 160 || rect.bottom - rect.top < 160 {
                return BOOL(1);
            }
            let radius = if !IsZoomed(hwnd).as_bool() && ctx.corner_radius > 0 {
                let dpi = GetDpiForWindow(hwnd);
                let scale = if dpi > 0 { dpi as f32 / 96.0 } else { 1.0 };
                (ctx.corner_radius as f32 * scale).round() as i32
            } else {
                0
            };
            ctx.cands.push(Cand { rect, radius });
            BOOL(1)
        }

        let mut ctx = EnumCtx {
            fg,
            active_mon,
            corner_radius,
            cands: Vec::new(),
        };
        let _ = EnumWindows(Some(enum_split_proc), LPARAM(&mut ctx as *mut EnumCtx as isize));

        let mut group: Vec<(RECT, i32)> = vec![(fg_rect, fg_radius)];
        let mut used = vec![false; ctx.cands.len()];

        // Iteratively attach adjacent non-overlapping tiled windows in Z-order
        loop {
            let mut added = false;
            for (idx, cand) in ctx.cands.iter().enumerate() {
                if used[idx] {
                    continue;
                }
                // Skip if occluded by an earlier non-group window in Z-order
                let cand_area = rect_area(cand.rect);
                let occluded = ctx.cands[..idx].iter().enumerate().any(|(prev_idx, prev)| {
                    !used[prev_idx] && rect_intersection_area(cand.rect, prev.rect) * 3 > cand_area
                });
                if occluded {
                    continue;
                }

                let non_overlapping_all = group.iter().all(|(gr, _)| {
                    let min_a = rect_area(*gr).min(cand_area);
                    min_a > 0 && rect_intersection_area(*gr, cand.rect) * 50 <= min_a
                });
                if !non_overlapping_all {
                    continue;
                }

                if group.iter().any(|(gr, _)| rects_are_split_adjacent(*gr, cand.rect)) {
                    group.push((cand.rect, cand.radius));
                    used[idx] = true;
                    added = true;
                }
            }
            if !added {
                break;
            }
        }

        group
    }

    unsafe fn apply_multi_cutout_region(overlay: &OverlayWindow, panes: &[(RECT, i32)]) {
        let w = overlay.rect.right - overlay.rect.left;
        let h = overlay.rect.bottom - overlay.rect.top;
        if panes.is_empty() {
            let _ = SetWindowRgn(overlay.hwnd, HRGN::default(), true);
            return;
        }

        let mut cur_rgn = CreateRectRgn(0, 0, w, h);
        let mut any_hole = false;

        for &(ar, radius_px) in panes {
            let ix0 = ar.left.max(overlay.rect.left);
            let iy0 = ar.top.max(overlay.rect.top);
            let ix1 = ar.right.min(overlay.rect.right);
            let iy1 = ar.bottom.min(overlay.rect.bottom);
            if ix1 <= ix0 || iy1 <= iy0 {
                continue;
            }
            any_hole = true;
            let local_l = ar.left - overlay.rect.left;
            let local_t = ar.top - overlay.rect.top;
            let local_r = ar.right - overlay.rect.left;
            let local_b = ar.bottom - overlay.rect.top;

            let hole_rgn = if radius_px > 0 {
                CreateRoundRectRgn(local_l, local_t, local_r, local_b, radius_px * 2, radius_px * 2)
            } else {
                CreateRectRgn(local_l, local_t, local_r, local_b)
            };
            let next_rgn = CreateRectRgn(0, 0, w, h);
            let _ = CombineRgn(next_rgn, cur_rgn, hole_rgn, RGN_DIFF);
            let _ = DeleteObject(cur_rgn);
            let _ = DeleteObject(hole_rgn);
            cur_rgn = next_rgn;
        }

        if !any_hole {
            let _ = DeleteObject(cur_rgn);
            let _ = SetWindowRgn(overlay.hwnd, HRGN::default(), true);
            return;
        }

        // SetWindowRgn takes ownership of cur_rgn when it succeeds
        if SetWindowRgn(overlay.hwnd, cur_rgn, true) == 0 {
            let _ = DeleteObject(cur_rgn);
        }
    }

    unsafe fn is_window_fullscreen(hwnd: HWND, mon_rect: RECT) -> bool {
        if IsZoomed(hwnd).as_bool() {
            let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
            let has_frame = (style & (WS_CAPTION.0 | WS_THICKFRAME.0)) != 0;
            if has_frame {
                return false;
            }
        }
        let wr = get_extended_frame_bounds(hwnd);
        wr.left <= mon_rect.left
            && wr.top <= mon_rect.top
            && wr.right >= mon_rect.right
            && wr.bottom >= mon_rect.bottom
    }

    unsafe fn refresh_dimming(hwnd_hint: Option<HWND>) {
        let cfg = {
            let guard = shared().lock().unwrap();
            guard.config.clone()
        };

        let colorref = parse_hex_colorref(&cfg.dim_color);
        let mon_infos = sync_overlay_windows(colorref);

        let fg = hwnd_hint.unwrap_or_else(|| GetForegroundWindow());
        let taskbar = FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null());
        let taskbar_detected = IsWindow(taskbar).as_bool();

        let (active_exe, active_title, fg_class) = if IsWindow(fg).as_bool() {
            (get_window_exe_name(fg), get_window_title(fg), get_window_class(fg))
        } else {
            (String::new(), String::new(), String::new())
        };

        let is_desktop = fg_class == "Progman" || fg_class == "WorkerW" || !IsWindow(fg).as_bool();
        let is_shell_popup = fg_class == "Shell_TrayWnd"
            || fg_class == "NotifyIconOverflowWindow"
            || fg_class == "TaskListThumbnailWnd";

        let is_excluded = !active_exe.is_empty()
            && cfg.excluded_apps.iter().any(|e| e.eq_ignore_ascii_case(&active_exe));

        let active_mon = if IsWindow(fg).as_bool() {
            MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST)
        } else {
            HMONITOR::default()
        };

        let mut paused_reason: Option<String> = None;
        if !cfg.enabled {
            paused_reason = Some("Off".to_string());
        } else if is_excluded {
            paused_reason = Some(format!("Paused (Excluded: {})", active_exe));
        } else if (is_desktop || is_shell_popup) && !cfg.dim_on_desktop {
            paused_reason = Some("Paused (Desktop)".to_string());
        } else if cfg.pause_on_fullscreen && !is_desktop && !is_shell_popup && IsWindow(fg).as_bool() {
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(active_mon, &mut info).as_bool() && is_window_fullscreen(fg, info.rcMonitor) {
                paused_reason = Some("Paused (Fullscreen)".to_string());
            }
        }

        let target_alpha = if paused_reason.is_some() {
            0u8
        } else {
            ((cfg.dim_percent.clamp(5, 92) as f32 / 100.0) * 255.0).round() as u8
        };

        let active_rect = if IsWindow(fg).as_bool() && !is_desktop && !is_shell_popup && !IsIconic(fg).as_bool() {
            Some(get_extended_frame_bounds(fg))
        } else {
            None
        };

        let dpi_radius = if IsWindow(fg).as_bool() && !IsZoomed(fg).as_bool() && cfg.corner_radius > 0 {
            let dpi = GetDpiForWindow(fg);
            let scale = if dpi > 0 { dpi as f32 / 96.0 } else { 1.0 };
            (cfg.corner_radius as f32 * scale).round() as i32
        } else {
            0
        };

        let split_panes: Vec<(RECT, i32)> = if let Some(ar) = active_rect {
            if cfg.keep_split_apps_bright {
                let mut info = MONITORINFO {
                    cbSize: size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                if GetMonitorInfoW(active_mon, &mut info).as_bool() {
                    collect_split_group(fg, ar, active_mon, info.rcWork, cfg.corner_radius)
                } else {
                    vec![(ar, dpi_radius)]
                }
            } else {
                vec![(ar, dpi_radius)]
            }
        } else {
            Vec::new()
        };
        let is_split_active = split_panes.len() > 1;

        let fg_is_topmost = if IsWindow(fg).as_bool() {
            (GetWindowLongW(fg, GWL_EXSTYLE) & WS_EX_TOPMOST.0 as i32) != 0
        } else {
            false
        };

        let mut any_fading = false;

        OVERLAYS.with(|cell| {
            let mut overlays = cell.borrow_mut();
            for o in overlays.iter_mut() {
                let mon_allowed = match cfg.multi_monitor_mode {
                    MultiMonitorMode::All => true,
                    MultiMonitorMode::ActiveOnly => o.monitor == active_mon,
                };

                let mon_target = if mon_allowed { target_alpha } else { 0 };
                o.target_alpha = mon_target;

                if mon_target > 0 {
                    // Position in Z-order & region
                    let effective_mode = if is_split_active && o.monitor == active_mon {
                        DimMode::Cutout
                    } else {
                        cfg.mode.clone()
                    };
                    match effective_mode {
                        DimMode::Backdrop => {
                            let _ = SetWindowRgn(o.hwnd, HRGN::default(), true);
                            if (is_desktop || is_shell_popup) && taskbar_detected && cfg.windhawk_taskbar_safe {
                                set_overlay_topmost_band(o.hwnd, true);
                                let _ = SetWindowPos(
                                    o.hwnd,
                                    taskbar,
                                    o.rect.left,
                                    o.rect.top,
                                    o.rect.right - o.rect.left,
                                    o.rect.bottom - o.rect.top,
                                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                                );
                            } else if is_desktop {
                                set_overlay_topmost_band(o.hwnd, false);
                                let _ = SetWindowPos(
                                    o.hwnd,
                                    HWND_TOP,
                                    o.rect.left,
                                    o.rect.top,
                                    o.rect.right - o.rect.left,
                                    o.rect.bottom - o.rect.top,
                                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                                );
                            } else if IsWindow(fg).as_bool() {
                                set_overlay_topmost_band(o.hwnd, fg_is_topmost);
                                // Place directly behind active window in Z-order!
                                let _ = SetWindowPos(
                                    o.hwnd,
                                    fg,
                                    o.rect.left,
                                    o.rect.top,
                                    o.rect.right - o.rect.left,
                                    o.rect.bottom - o.rect.top,
                                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                                );
                            } else {
                                set_overlay_topmost_band(o.hwnd, false);
                                let _ = SetWindowPos(
                                    o.hwnd,
                                    HWND_BOTTOM,
                                    o.rect.left,
                                    o.rect.top,
                                    o.rect.right - o.rect.left,
                                    o.rect.bottom - o.rect.top,
                                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                                );
                            }
                        }
                        DimMode::Cutout => {
                            set_overlay_topmost_band(o.hwnd, true);
                            apply_multi_cutout_region(o, &split_panes);
                            let insert_after = if cfg.windhawk_taskbar_safe && taskbar_detected {
                                taskbar
                            } else {
                                HWND_TOPMOST
                            };
                            let _ = SetWindowPos(
                                o.hwnd,
                                insert_after,
                                o.rect.left,
                                o.rect.top,
                                o.rect.right - o.rect.left,
                                o.rect.bottom - o.rect.top,
                                SWP_NOACTIVATE | SWP_SHOWWINDOW,
                            );
                        }
                    }

                    let _ = ShowWindow(o.hwnd, SW_SHOWNOACTIVATE);
                }

                if !cfg.smooth_fade {
                    o.current_alpha = mon_target;
                    let _ = SetLayeredWindowAttributes(o.hwnd, COLORREF(0), o.current_alpha, LWA_ALPHA);
                    if o.current_alpha == 0 {
                        let _ = ShowWindow(o.hwnd, SW_HIDE);
                    }
                } else if o.current_alpha != o.target_alpha {
                    any_fading = true;
                }
            }
        });

        if cfg.smooth_fade && any_fading {
            FADE_TIMER_ID.with(|cell| {
                if cell.get() == 0 {
                    let id = SetTimer(HWND::default(), 0, 12, None);
                    cell.set(id);
                }
            });
        }

        let state_label = paused_reason.unwrap_or_else(|| {
            if is_split_active {
                format!("Active · Split Focus ({} apps)", split_panes.len())
            } else {
                match cfg.mode {
                    DimMode::Backdrop => "Active · Z-Order Backdrop".to_string(),
                    DimMode::Cutout => "Active · DWM Cutout".to_string(),
                }
            }
        });

        let new_status = RuntimeStatus {
            active: cfg.enabled && target_alpha > 0,
            state_label,
            active_exe,
            active_title,
            taskbar_detected,
            monitors: mon_infos,
        };

        let app_opt = {
            let mut guard = shared().lock().unwrap();
            guard.status = new_status.clone();
            guard.app_handle.clone()
        };

        if let Some(app) = app_opt {
            let _ = app.emit("zenfocus://status", new_status);
        }
    }

    unsafe fn step_fade() {
        let mut still_fading = false;
        OVERLAYS.with(|cell| {
            let mut overlays = cell.borrow_mut();
            for o in overlays.iter_mut() {
                if o.current_alpha == o.target_alpha {
                    continue;
                }
                let diff = o.target_alpha as i16 - o.current_alpha as i16;
                let step = (diff.abs() / 3).max(12);
                let next = if diff > 0 {
                    (o.current_alpha as i16 + step).min(o.target_alpha as i16) as u8
                } else {
                    (o.current_alpha as i16 - step).max(o.target_alpha as i16) as u8
                };
                o.current_alpha = next;
                let _ = SetLayeredWindowAttributes(o.hwnd, COLORREF(0), next, LWA_ALPHA);
                if next == 0 {
                    let _ = ShowWindow(o.hwnd, SW_HIDE);
                } else {
                    still_fading = true;
                }
                if o.current_alpha != o.target_alpha {
                    still_fading = true;
                }
            }
        });

        if !still_fading {
            FADE_TIMER_ID.with(|cell| {
                let id = cell.get();
                if id != 0 {
                    let _ = KillTimer(HWND::default(), id);
                    cell.set(0);
                }
            });
        }
    }

    unsafe extern "system" fn win_event_proc(
        _hook: HWINEVENTHOOK,
        event: u32,
        hwnd: HWND,
        id_object: i32,
        _id_child: i32,
        _thread: u32,
        _time: u32,
    ) {
        if id_object != OBJID_WINDOW {
            return;
        }
        if event == EVENT_OBJECT_LOCATIONCHANGE {
            let fg = GetForegroundWindow();
            if hwnd != fg {
                return;
            }
            let now = Instant::now();
            let throttled = LAST_MOVE_TICK.with(|t| {
                if let Some(prev) = t.get() {
                    if now.duration_since(prev).as_millis() < 14 {
                        return true;
                    }
                }
                t.set(Some(now));
                false
            });
            if throttled {
                return;
            }
        }
        refresh_dimming(None);
    }

    pub fn start_engine(app: AppHandle, initial_config: ZenConfig) {
        {
            let mut guard = shared().lock().unwrap();
            guard.config = initial_config;
            guard.app_handle = Some(app);
        }

        std::thread::spawn(move || unsafe {
            let tid = GetCurrentThreadId();
            {
                let mut guard = shared().lock().unwrap();
                guard.thread_id = tid;
            }

            let _ = RegisterHotKey(
                HWND::default(),
                HOTKEY_WIN_SHIFT_Z,
                MOD_WIN | MOD_SHIFT | MOD_NOREPEAT,
                b'Z' as u32,
            );
            let _ = RegisterHotKey(
                HWND::default(),
                HOTKEY_CTRL_ALT_Z,
                MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
                b'Z' as u32,
            );

            let h1 = SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                None,
                Some(win_event_proc),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            );
            let h2 = SetWinEventHook(
                EVENT_SYSTEM_MOVESIZEEND,
                EVENT_SYSTEM_MOVESIZEEND,
                None,
                Some(win_event_proc),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            );
            let h3 = SetWinEventHook(
                EVENT_SYSTEM_MINIMIZESTART,
                EVENT_SYSTEM_MINIMIZEEND,
                None,
                Some(win_event_proc),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            );
            let h4 = SetWinEventHook(
                EVENT_OBJECT_LOCATIONCHANGE,
                EVENT_OBJECT_LOCATIONCHANGE,
                None,
                Some(win_event_proc),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            );

            let watchdog_id = SetTimer(HWND::default(), 0, 400, None);
            WATCHDOG_TIMER_ID.with(|c| c.set(watchdog_id));
            refresh_dimming(None);

            let mut msg = MSG::default();
            while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
                match msg.message {
                    WM_HOTKEY | WM_ZEN_TOGGLE => {
                        let new_cfg = {
                            let mut guard = shared().lock().unwrap();
                            guard.config.enabled = !guard.config.enabled;
                            guard.config.clone()
                        };
                        let _ = crate::config::save_config(&new_cfg);
                        if let Some(app) = shared().lock().unwrap().app_handle.clone() {
                            let _ = app.emit("zenfocus://config", new_cfg);
                        }
                        refresh_dimming(None);
                    }
                    WM_ZEN_REFRESH => {
                        refresh_dimming(None);
                    }
                    WM_TIMER => {
                        let fade_id = FADE_TIMER_ID.with(|c| c.get());
                        let wd_id = WATCHDOG_TIMER_ID.with(|c| c.get());
                        if fade_id != 0 && msg.wParam.0 == fade_id {
                            step_fade();
                        } else if wd_id != 0 && msg.wParam.0 == wd_id {
                            refresh_dimming(None);
                        }
                    }
                    WM_ZEN_QUIT => {
                        break;
                    }
                    _ => {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
            }

            let _ = UnregisterHotKey(HWND::default(), HOTKEY_WIN_SHIFT_Z);
            let _ = UnregisterHotKey(HWND::default(), HOTKEY_CTRL_ALT_Z);
            let _ = UnhookWinEvent(h1);
            let _ = UnhookWinEvent(h2);
            let _ = UnhookWinEvent(h3);
            let _ = UnhookWinEvent(h4);
            OVERLAYS.with(|cell| {
                for o in cell.borrow_mut().drain(..) {
                    if IsWindow(o.hwnd).as_bool() {
                        let _ = DestroyWindow(o.hwnd);
                    }
                }
            });
        });
    }

    pub fn update_config(cfg: ZenConfig) {
        let tid = {
            let mut guard = shared().lock().unwrap();
            guard.config = cfg;
            guard.thread_id
        };
        if tid != 0 {
            unsafe {
                let _ = PostThreadMessageW(tid, WM_ZEN_REFRESH, WPARAM(0), LPARAM(0));
            }
        }
    }

    pub fn toggle_enabled() -> ZenConfig {
        let (cfg, tid) = {
            let mut guard = shared().lock().unwrap();
            guard.config.enabled = !guard.config.enabled;
            (guard.config.clone(), guard.thread_id)
        };
        let _ = crate::config::save_config(&cfg);
        if tid != 0 {
            unsafe {
                let _ = PostThreadMessageW(tid, WM_ZEN_REFRESH, WPARAM(0), LPARAM(0));
            }
        }
        cfg
    }

    pub fn get_config() -> ZenConfig {
        shared().lock().unwrap().config.clone()
    }

    pub fn get_status() -> RuntimeStatus {
        shared().lock().unwrap().status.clone()
    }

    pub fn list_running_apps() -> Vec<RunningAppInfo> {
        struct CollectCtx {
            seen: HashSet<String>,
            items: Vec<RunningAppInfo>,
        }

        unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let ctx = &mut *(lparam.0 as *mut CollectCtx);
            if !IsWindowVisible(hwnd).as_bool() {
                return BOOL(1);
            }
            let title = get_window_title(hwnd);
            if title.is_empty() {
                return BOOL(1);
            }
            let exe = get_window_exe_name(hwnd);
            if exe.is_empty()
                || exe == "zenfocus.exe"
                || exe == "textinputhost.exe"
                || exe == "applicationframehost.exe"
            {
                return BOOL(1);
            }
            if ctx.seen.insert(exe.clone()) {
                ctx.items.push(RunningAppInfo {
                    exe_name: exe,
                    title,
                });
            }
            BOOL(1)
        }

        let mut ctx = CollectCtx {
            seen: HashSet::new(),
            items: Vec::new(),
        };
        unsafe {
            let _ = EnumWindows(Some(enum_proc), LPARAM(&mut ctx as *mut CollectCtx as isize));
        }
        ctx.items.sort_by(|a, b| a.exe_name.cmp(&b.exe_name));
        ctx.items
    }

    pub fn shutdown() {
        let tid = shared().lock().unwrap().thread_id;
        if tid != 0 {
            unsafe {
                let _ = PostThreadMessageW(tid, WM_ZEN_QUIT, WPARAM(0), LPARAM(0));
            }
        }
    }
}

#[cfg(target_os = "windows")]
pub use win_impl::*;
