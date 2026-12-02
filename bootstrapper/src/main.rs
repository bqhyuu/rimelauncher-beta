#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(not(windows))]
fn main() {
    eprintln!("rimelauncher-bootstrap is a Windows native bootstrapper; use install.sh on Unix.");
}

#[cfg(windows)]
fn main() {
    win::run();
}

#[cfg(windows)]
#[allow(non_camel_case_types)]
mod win {
    use std::ffi::OsStr;
    use std::fs::{self, File};
    use std::io::Write;
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Path, PathBuf};
    use std::ptr::{null, null_mut};
    use std::sync::{Mutex, OnceLock};
    use std::thread;

    const HOST: &str = "rimelauncher.vercel.app";
    const MANIFEST_PATH: &str = "/update/latest.json";
    const CHECKSUM_PATH: &str = "/downloads/SHA256SUMS.txt";
    const ALLOWED_URL_PREFIX: &str = "https://rimelauncher.vercel.app/downloads/";
    const SETUP_FILENAME: &str = "RimeLauncher-setup.exe";
    const MAX_JSON_BYTES: usize = 256 * 1024;
    const MAX_INSTALLER_BYTES: u64 = 128 * 1024 * 1024;

    const WIN_W: i32 = 460;
    const WIN_H: i32 = 224;
    const WM_DESTROY: u32 = 0x0002;
    const WM_PAINT: u32 = 0x000F;
    const WM_CLOSE: u32 = 0x0010;
    const WM_ERASEBKGND: u32 = 0x0014;
    const WM_NCHITTEST: u32 = 0x0084;
    const WM_APP_UPDATE: u32 = 0x8001;
    const WM_APP_DONE: u32 = 0x8002;
    const WM_APP_ERROR: u32 = 0x8003;
    const HTCAPTION: isize = 2;
    const WS_POPUP: u32 = 0x8000_0000;
    const WS_VISIBLE: u32 = 0x1000_0000;
    const WS_EX_TOPMOST: u32 = 0x0000_0008;
    const WS_EX_APPWINDOW: u32 = 0x0004_0000;
    const SW_SHOW: i32 = 5;
    const SM_CXSCREEN: i32 = 0;
    const SM_CYSCREEN: i32 = 1;
    const TRANSPARENT: i32 = 1;
    const DT_LEFT: u32 = 0x0000_0000;
    const DT_RIGHT: u32 = 0x0000_0002;
    const DT_SINGLELINE: u32 = 0x0000_0020;
    const DT_END_ELLIPSIS: u32 = 0x0000_8000;
    const MB_OK: u32 = 0x0000_0000;
    const MB_ICONERROR: u32 = 0x0000_0010;
    const IDC_ARROW: usize = 32512;
    const PS_SOLID: i32 = 0;
    const NULL_BRUSH: i32 = 5;

    const WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY: u32 = 4;
    const WINHTTP_ACCESS_TYPE_DEFAULT_PROXY: u32 = 0;
    const WINHTTP_FLAG_SECURE: u32 = 0x0080_0000;
    const WINHTTP_QUERY_STATUS_CODE: u32 = 19;
    const WINHTTP_QUERY_CONTENT_LENGTH: u32 = 5;
    const WINHTTP_QUERY_FLAG_NUMBER: u32 = 0x2000_0000;
    const WINHTTP_OPTION_REDIRECT_POLICY: u32 = 88;
    const WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP: u32 = 1;
    const INTERNET_DEFAULT_HTTPS_PORT: u16 = 443;
    const INFINITE: u32 = 0xFFFF_FFFF;

    type HWND = *mut core::ffi::c_void;
    type HINSTANCE = *mut core::ffi::c_void;
    type HDC = *mut core::ffi::c_void;
    type HGDIOBJ = *mut core::ffi::c_void;
    type HBRUSH = *mut core::ffi::c_void;
    type HPEN = *mut core::ffi::c_void;
    type HFONT = *mut core::ffi::c_void;
    type HICON = *mut core::ffi::c_void;
    type HCURSOR = *mut core::ffi::c_void;
    type HINTERNET = *mut core::ffi::c_void;
    type HANDLE = *mut core::ffi::c_void;
    type BCRYPT_ALG_HANDLE = *mut core::ffi::c_void;
    type BCRYPT_HASH_HANDLE = *mut core::ffi::c_void;
    type WNDPROC = unsafe extern "system" fn(HWND, u32, usize, isize) -> isize;

    #[repr(C)]
    struct RECT {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[repr(C)]
    struct PAINTSTRUCT {
        hdc: HDC,
        f_erase: i32,
        rc_paint: RECT,
        f_restore: i32,
        f_inc_update: i32,
        rgb_reserved: [u8; 32],
    }

    #[repr(C)]
    struct POINT {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    struct MSG {
        hwnd: HWND,
        message: u32,
        w_param: usize,
        l_param: isize,
        time: u32,
        pt: POINT,
    }

    #[repr(C)]
    struct WNDCLASSEXW {
        cb_size: u32,
        style: u32,
        lpfn_wnd_proc: WNDPROC,
        cb_cls_extra: i32,
        cb_wnd_extra: i32,
        h_instance: HINSTANCE,
        h_icon: HICON,
        h_cursor: HCURSOR,
        hbr_background: HBRUSH,
        lpsz_menu_name: *const u16,
        lpsz_class_name: *const u16,
        h_icon_sm: HICON,
    }

    #[repr(C)]
    struct STARTUPINFOW {
        cb: u32,
        lp_reserved: *mut u16,
        lp_desktop: *mut u16,
        lp_title: *mut u16,
        dw_x: u32,
        dw_y: u32,
        dw_x_size: u32,
        dw_y_size: u32,
        dw_x_count_chars: u32,
        dw_y_count_chars: u32,
        dw_fill_attribute: u32,
        dw_flags: u32,
        w_show_window: u16,
        cb_reserved2: u16,
        lp_reserved2: *mut u8,
        h_std_input: HANDLE,
        h_std_output: HANDLE,
        h_std_error: HANDLE,
    }

    #[repr(C)]
    struct PROCESS_INFORMATION {
        h_process: HANDLE,
        h_thread: HANDLE,
        dw_process_id: u32,
        dw_thread_id: u32,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(lp_module_name: *const u16) -> HINSTANCE;
        fn CreateProcessW(
            lp_application_name: *const u16,
            lp_command_line: *mut u16,
            lp_process_attributes: *mut core::ffi::c_void,
            lp_thread_attributes: *mut core::ffi::c_void,
            b_inherit_handles: i32,
            dw_creation_flags: u32,
            lp_environment: *mut core::ffi::c_void,
            lp_current_directory: *const u16,
            lp_startup_info: *const STARTUPINFOW,
            lp_process_information: *mut PROCESS_INFORMATION,
        ) -> i32;
        fn WaitForSingleObject(h_handle: HANDLE, dw_milliseconds: u32) -> u32;
        fn GetExitCodeProcess(h_process: HANDLE, lp_exit_code: *mut u32) -> i32;
        fn CloseHandle(h_object: HANDLE) -> i32;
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
            h_wnd_parent: HWND,
            h_menu: HANDLE,
            h_instance: HINSTANCE,
            lp_param: *mut core::ffi::c_void,
        ) -> HWND;
        fn ShowWindow(h_wnd: HWND, n_cmd_show: i32) -> i32;
        fn UpdateWindow(h_wnd: HWND) -> i32;
        fn GetMessageW(lp_msg: *mut MSG, h_wnd: HWND, w_msg_filter_min: u32, w_msg_filter_max: u32) -> i32;
        fn TranslateMessage(lp_msg: *const MSG) -> i32;
        fn DispatchMessageW(lp_msg: *const MSG) -> isize;
        fn DefWindowProcW(h_wnd: HWND, msg: u32, w_param: usize, l_param: isize) -> isize;
        fn PostQuitMessage(n_exit_code: i32);
        fn PostMessageW(h_wnd: HWND, msg: u32, w_param: usize, l_param: isize) -> i32;
        fn DestroyWindow(h_wnd: HWND) -> i32;
        fn InvalidateRect(h_wnd: HWND, lp_rect: *const RECT, b_erase: i32) -> i32;
        fn BeginPaint(h_wnd: HWND, lp_paint: *mut PAINTSTRUCT) -> HDC;
        fn EndPaint(h_wnd: HWND, lp_paint: *const PAINTSTRUCT) -> i32;
        fn FillRect(h_dc: HDC, lprc: *const RECT, hbr: HBRUSH) -> i32;
        fn DrawTextW(hdc: HDC, lpch_text: *const u16, cch_text: i32, lprc: *mut RECT, format: u32) -> i32;
        fn GetSystemMetrics(n_index: i32) -> i32;
        fn LoadCursorW(h_instance: HINSTANCE, lp_cursor_name: *const u16) -> HCURSOR;
        fn LoadIconW(h_instance: HINSTANCE, lp_icon_name: *const u16) -> HICON;
        fn MessageBoxW(h_wnd: HWND, lp_text: *const u16, lp_caption: *const u16, u_type: u32) -> i32;
    }

    #[link(name = "gdi32")]
    extern "system" {
        fn CreateSolidBrush(color: u32) -> HBRUSH;
        fn CreatePen(i_style: i32, c_width: i32, color: u32) -> HPEN;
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
        ) -> HFONT;
        fn SelectObject(hdc: HDC, h: HGDIOBJ) -> HGDIOBJ;
        fn DeleteObject(ho: HGDIOBJ) -> i32;
        fn SetBkMode(hdc: HDC, mode: i32) -> i32;
        fn SetTextColor(hdc: HDC, color: u32) -> u32;
        fn Rectangle(hdc: HDC, left: i32, top: i32, right: i32, bottom: i32) -> i32;
        fn RoundRect(hdc: HDC, left: i32, top: i32, right: i32, bottom: i32, width: i32, height: i32) -> i32;
        fn GetStockObject(i: i32) -> HGDIOBJ;
    }

    #[link(name = "winhttp")]
    extern "system" {
        fn WinHttpOpen(
            psz_agent_w: *const u16,
            dw_access_type: u32,
            psz_proxy_w: *const u16,
            psz_proxy_bypass_w: *const u16,
            dw_flags: u32,
        ) -> HINTERNET;
        fn WinHttpConnect(
            h_session: HINTERNET,
            pswz_server_name: *const u16,
            n_server_port: u16,
            dw_reserved: u32,
        ) -> HINTERNET;
        fn WinHttpOpenRequest(
            h_connect: HINTERNET,
            pwsz_verb: *const u16,
            pwsz_object_name: *const u16,
            pwsz_version: *const u16,
            pwsz_referrer: *const u16,
            ppwsz_accept_types: *const *const u16,
            dw_flags: u32,
        ) -> HINTERNET;
        fn WinHttpSetOption(
            h_internet: HINTERNET,
            dw_option: u32,
            lp_buffer: *const core::ffi::c_void,
            dw_buffer_length: u32,
        ) -> i32;
        fn WinHttpSendRequest(
            h_request: HINTERNET,
            lpsz_headers: *const u16,
            dw_headers_length: u32,
            lp_optional: *mut core::ffi::c_void,
            dw_optional_length: u32,
            dw_total_length: u32,
            dw_context: usize,
        ) -> i32;
        fn WinHttpReceiveResponse(h_request: HINTERNET, lp_reserved: *mut core::ffi::c_void) -> i32;
        fn WinHttpQueryHeaders(
            h_request: HINTERNET,
            dw_info_level: u32,
            pwsz_name: *const u16,
            lp_buffer: *mut core::ffi::c_void,
            lpdw_buffer_length: *mut u32,
            lpdw_index: *mut u32,
        ) -> i32;
        fn WinHttpQueryDataAvailable(h_request: HINTERNET, lpdw_number_of_bytes_available: *mut u32) -> i32;
        fn WinHttpReadData(
            h_request: HINTERNET,
            lp_buffer: *mut core::ffi::c_void,
            dw_number_of_bytes_to_read: u32,
            lpdw_number_of_bytes_read: *mut u32,
        ) -> i32;
        fn WinHttpCloseHandle(h_internet: HINTERNET) -> i32;
    }

    #[link(name = "bcrypt")]
    extern "system" {
        fn BCryptOpenAlgorithmProvider(
            ph_algorithm: *mut BCRYPT_ALG_HANDLE,
            psz_alg_id: *const u16,
            psz_implementation: *const u16,
            dw_flags: u32,
        ) -> i32;
        fn BCryptCloseAlgorithmProvider(h_algorithm: BCRYPT_ALG_HANDLE, dw_flags: u32) -> i32;
        fn BCryptCreateHash(
            h_algorithm: BCRYPT_ALG_HANDLE,
            ph_hash: *mut BCRYPT_HASH_HANDLE,
            pb_hash_object: *mut u8,
            cb_hash_object: u32,
            pb_secret: *const u8,
            cb_secret: u32,
            dw_flags: u32,
        ) -> i32;
        fn BCryptHashData(
            h_hash: BCRYPT_HASH_HANDLE,
            pb_input: *const u8,
            cb_input: u32,
            dw_flags: u32,
        ) -> i32;
        fn BCryptFinishHash(
            h_hash: BCRYPT_HASH_HANDLE,
            pb_output: *mut u8,
            cb_output: u32,
            dw_flags: u32,
        ) -> i32;
        fn BCryptDestroyHash(h_hash: BCRYPT_HASH_HANDLE) -> i32;
    }

    struct UiState {
        version: String,
        status: String,
        metrics: String,
        pct: u32,
        error: Option<String>,
    }

    static UI: OnceLock<Mutex<UiState>> = OnceLock::new();

    fn ui_state() -> &'static Mutex<UiState> {
        UI.get_or_init(|| {
            Mutex::new(UiState {
                version: "Latest".to_string(),
                status: "Checking latest RimeLauncher release...".to_string(),
                metrics: String::new(),
                pct: 6,
                error: None,
            })
        })
    }

    fn set_ui(hwnd: HWND, version: Option<&str>, status: &str, metrics: &str, pct: u32) {
        if let Ok(mut st) = ui_state().lock() {
            if let Some(v) = version {
                st.version = v.to_string();
            }
            st.status = status.to_string();
            st.metrics = metrics.to_string();
            st.pct = pct.min(100);
        }
        unsafe {
            PostMessageW(hwnd, WM_APP_UPDATE, 0, 0);
        }
    }

    fn wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(Some(0)).collect()
    }

    fn rgb(r: u8, g: u8, b: u8) -> u32 {
        (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
    }

    unsafe fn paint_window(hwnd: HWND) {
        let mut ps: PAINTSTRUCT = core::mem::zeroed();
        let hdc = BeginPaint(hwnd, &mut ps);
        if hdc.is_null() {
            return;
        }

        let (ver, status, metrics, pct) = {
            let st = ui_state().lock().unwrap();
            (st.version.clone(), st.status.clone(), st.metrics.clone(), st.pct)
        };

        let bg = CreateSolidBrush(rgb(7, 13, 23));
        let full = RECT { left: 0, top: 0, right: WIN_W, bottom: WIN_H };
        FillRect(hdc, &full, bg);
        DeleteObject(bg as HGDIOBJ);

        // Top subtle cyan accent bar
        let accent_br = CreateSolidBrush(rgb(56, 189, 248));
        let top_bar = RECT { left: 0, top: 0, right: WIN_W, bottom: 3 };
        FillRect(hdc, &top_bar, accent_br);
        DeleteObject(accent_br as HGDIOBJ);

        // Outer hairline border
        let border_pen = CreatePen(PS_SOLID, 1, rgb(42, 72, 102));
        let old_pen = SelectObject(hdc, border_pen as HGDIOBJ);
        let old_brush = SelectObject(hdc, GetStockObject(NULL_BRUSH));
        Rectangle(hdc, 0, 0, WIN_W, WIN_H);
        SelectObject(hdc, old_brush);
        SelectObject(hdc, old_pen);
        DeleteObject(border_pen as HGDIOBJ);

        SetBkMode(hdc, TRANSPARENT);
        let face = wide("Segoe UI");
        let font_title = CreateFontW(-26, 0, 0, 0, 700, 0, 0, 0, 0, 0, 0, 5, 0, face.as_ptr());
        let font_pill = CreateFontW(-13, 0, 0, 0, 600, 0, 0, 0, 0, 0, 0, 5, 0, face.as_ptr());
        let font_body = CreateFontW(-14, 0, 0, 0, 500, 0, 0, 0, 0, 0, 0, 5, 0, face.as_ptr());
        let font_sub = CreateFontW(-12, 0, 0, 0, 400, 0, 0, 0, 0, 0, 0, 5, 0, face.as_ptr());

        // Title: RimeLauncher
        let old_font = SelectObject(hdc, font_title as HGDIOBJ);
        SetTextColor(hdc, rgb(242, 247, 252));
        let mut r_title = RECT { left: 28, top: 34, right: WIN_W - 28, bottom: 70 };
        let t_w = wide("RimeLauncher");
        DrawTextW(hdc, t_w.as_ptr(), -1, &mut r_title, DT_LEFT | DT_SINGLELINE);

        // Version badge text
        SelectObject(hdc, font_pill as HGDIOBJ);
        SetTextColor(hdc, rgb(125, 211, 252));
        let mut r_ver = RECT { left: 28, top: 68, right: WIN_W - 28, bottom: 92 };
        let v_w = wide(&format!("Installer  ·  {}", ver));
        DrawTextW(hdc, v_w.as_ptr(), -1, &mut r_ver, DT_LEFT | DT_SINGLELINE);

        // Status line + percentage
        SelectObject(hdc, font_body as HGDIOBJ);
        SetTextColor(hdc, rgb(224, 238, 250));
        let mut r_status = RECT { left: 28, top: 122, right: WIN_W - 92, bottom: 146 };
        let s_w = wide(&status);
        DrawTextW(hdc, s_w.as_ptr(), -1, &mut r_status, DT_LEFT | DT_SINGLELINE | DT_END_ELLIPSIS);

        SetTextColor(hdc, rgb(56, 189, 248));
        let mut r_pct = RECT { left: WIN_W - 90, top: 122, right: WIN_W - 28, bottom: 146 };
        let p_w = wide(&format!("{}%", pct));
        DrawTextW(hdc, p_w.as_ptr(), -1, &mut r_pct, DT_RIGHT | DT_SINGLELINE);

        // Progress track
        let track_left = 28;
        let track_top = 152;
        let track_right = WIN_W - 28;
        let track_bottom = 162;
        let track_br = CreateSolidBrush(rgb(20, 36, 58));
        let track_pen = CreatePen(PS_SOLID, 1, rgb(34, 58, 86));
        let op2 = SelectObject(hdc, track_pen as HGDIOBJ);
        let ob2 = SelectObject(hdc, track_br as HGDIOBJ);
        RoundRect(hdc, track_left, track_top, track_right, track_bottom, 8, 8);
        SelectObject(hdc, ob2);
        SelectObject(hdc, op2);
        DeleteObject(track_br as HGDIOBJ);
        DeleteObject(track_pen as HGDIOBJ);

        // Progress fill
        let track_w = track_right - track_left;
        let fill_w = ((track_w as u64 * pct as u64) / 100) as i32;
        if fill_w > 2 {
            let fill_br = CreateSolidBrush(rgb(56, 189, 248));
            let fill_pen = CreatePen(PS_SOLID, 1, rgb(45, 212, 191));
            let op3 = SelectObject(hdc, fill_pen as HGDIOBJ);
            let ob3 = SelectObject(hdc, fill_br as HGDIOBJ);
            RoundRect(hdc, track_left, track_top, track_left + fill_w, track_bottom, 8, 8);
            SelectObject(hdc, ob3);
            SelectObject(hdc, op3);
            DeleteObject(fill_br as HGDIOBJ);
            DeleteObject(fill_pen as HGDIOBJ);
        }

        // Sub metrics line
        SelectObject(hdc, font_sub as HGDIOBJ);
        SetTextColor(hdc, rgb(142, 166, 191));
        let mut r_met = RECT { left: 28, top: 174, right: WIN_W - 28, bottom: 196 };
        let m_w = wide(&metrics);
        DrawTextW(hdc, m_w.as_ptr(), -1, &mut r_met, DT_LEFT | DT_SINGLELINE | DT_END_ELLIPSIS);

        SelectObject(hdc, old_font);
        DeleteObject(font_title as HGDIOBJ);
        DeleteObject(font_pill as HGDIOBJ);
        DeleteObject(font_body as HGDIOBJ);
        DeleteObject(font_sub as HGDIOBJ);
        EndPaint(hwnd, &ps);
    }

    unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, w_param: usize, l_param: isize) -> isize {
        match msg {
            WM_ERASEBKGND => 1,
            WM_PAINT => {
                paint_window(hwnd);
                0
            }
            WM_NCHITTEST => HTCAPTION,
            WM_APP_UPDATE => {
                InvalidateRect(hwnd, null(), 0);
                0
            }
            WM_APP_DONE => {
                DestroyWindow(hwnd);
                0
            }
            WM_APP_ERROR => {
                let err_msg = ui_state()
                    .lock()
                    .ok()
                    .and_then(|s| s.error.clone())
                    .unwrap_or_else(|| "Installation failed.".to_string());
                let text = wide(&err_msg);
                let title = wide("RimeLauncher Setup");
                MessageBoxW(hwnd, text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR);
                DestroyWindow(hwnd);
                0
            }
            WM_CLOSE => 0,
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, w_param, l_param),
        }
    }

    struct HttpGuard(HINTERNET);
    impl Drop for HttpGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { WinHttpCloseHandle(self.0); }
            }
        }
    }

    fn open_https_request(path: &str) -> Result<(HttpGuard, HttpGuard, HttpGuard, u64), String> {
        let ua = wide("RimeLauncher-Bootstrap/0.2");
        let session = unsafe {
            let h = WinHttpOpen(ua.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, null(), null(), 0);
            if h.is_null() {
                WinHttpOpen(ua.as_ptr(), WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, null(), null(), 0)
            } else {
                h
            }
        };
        if session.is_null() {
            return Err("Failed to initialize Windows HTTP client.".into());
        }
        let session = HttpGuard(session);

        let host_w = wide(HOST);
        let connect = unsafe { WinHttpConnect(session.0, host_w.as_ptr(), INTERNET_DEFAULT_HTTPS_PORT, 0) };
        if connect.is_null() {
            return Err("Failed to connect to download server.".into());
        }
        let connect = HttpGuard(connect);

        let verb_w = wide("GET");
        let path_w = wide(path);
        let req = unsafe {
            WinHttpOpenRequest(
                connect.0,
                verb_w.as_ptr(),
                path_w.as_ptr(),
                null(),
                null(),
                null(),
                WINHTTP_FLAG_SECURE,
            )
        };
        if req.is_null() {
            return Err("Failed to create HTTPS request.".into());
        }
        let req = HttpGuard(req);

        let policy = WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP;
        unsafe {
            WinHttpSetOption(
                req.0,
                WINHTTP_OPTION_REDIRECT_POLICY,
                (&policy as *const u32).cast(),
                core::mem::size_of::<u32>() as u32,
            );
        }

        let sent = unsafe { WinHttpSendRequest(req.0, null(), 0, null_mut(), 0, 0, 0) };
        if sent == 0 {
            return Err("Unable to reach rimelauncher.vercel.app. Check your internet connection.".into());
        }
        if unsafe { WinHttpReceiveResponse(req.0, null_mut()) } == 0 {
            return Err("No response received from rimelauncher.vercel.app.".into());
        }

        let mut status_code: u32 = 0;
        let mut status_len = core::mem::size_of::<u32>() as u32;
        unsafe {
            WinHttpQueryHeaders(
                req.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                null(),
                (&mut status_code as *mut u32).cast(),
                &mut status_len,
                null_mut(),
            );
        }
        if status_code != 200 {
            return Err(format!("Download server returned HTTP {}.", status_code));
        }

        let mut content_len: u32 = 0;
        let mut cl_len = core::mem::size_of::<u32>() as u32;
        let ok_cl = unsafe {
            WinHttpQueryHeaders(
                req.0,
                WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER,
                null(),
                (&mut content_len as *mut u32).cast(),
                &mut cl_len,
                null_mut(),
            )
        };
        let total = if ok_cl != 0 { content_len as u64 } else { 0 };
        Ok((session, connect, req, total))
    }

    fn https_get_string(path: &str) -> Result<String, String> {
        let (_s, _c, req, _) = open_https_request(path)?;
        let mut out = Vec::new();
        let mut buf = [0u8; 8192];
        loop {
            let mut avail: u32 = 0;
            if unsafe { WinHttpQueryDataAvailable(req.0, &mut avail) } == 0 {
                return Err("Failed while reading server response.".into());
            }
            if avail == 0 {
                break;
            }
            let to_read = (avail as usize).min(buf.len()) as u32;
            let mut read: u32 = 0;
            if unsafe { WinHttpReadData(req.0, buf.as_mut_ptr().cast(), to_read, &mut read) } == 0 {
                return Err("Connection interrupted while reading data.".into());
            }
            if read == 0 {
                break;
            }
            if out.len() + read as usize > MAX_JSON_BYTES {
                return Err("Manifest response exceeded safe size limit.".into());
            }
            out.extend_from_slice(&buf[..read as usize]);
        }
        String::from_utf8(out).map_err(|_| "Server returned invalid UTF-8.".into())
    }

    fn extract_json_str(json: &str, key: &str) -> Option<String> {
        let needle = format!("\"{}\"", key);
        let idx = json.find(&needle)?;
        let rest = &json[idx + needle.len()..];
        let colon = rest.find(':')?;
        let after = rest[colon + 1..].trim_start();
        if !after.starts_with('"') {
            return None;
        }
        let mut out = String::new();
        let mut chars = after[1..].chars();
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                if let Some(esc) = chars.next() {
                    out.push(esc);
                }
            } else if ch == '"' {
                return Some(out);
            } else {
                out.push(ch);
            }
        }
        None
    }

    fn parse_windows_url(manifest: &str) -> Option<String> {
        let win_idx = manifest.find("\"windows-x86_64\"")?;
        let slice = &manifest[win_idx..];
        extract_json_str(slice, "url")
    }

    fn parse_expected_sha256(sums: &str, filename: &str) -> Option<String> {
        for line in sums.lines() {
            let trimmed = line.trim();
            let mut parts = trimmed.split_whitespace();
            let hash = parts.next()?;
            let name = parts.next()?.trim_start_matches('*');
            if name == filename && hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Some(hash.to_ascii_lowercase());
            }
        }
        None
    }

    fn sha256_file(path: &Path) -> Result<String, String> {
        let bytes = fs::read(path).map_err(|e| format!("Failed reading downloaded installer: {}", e))?;
        let alg_name = wide("SHA256");
        let mut alg: BCRYPT_ALG_HANDLE = null_mut();
        if unsafe { BCryptOpenAlgorithmProvider(&mut alg, alg_name.as_ptr(), null(), 0) } < 0 {
            return Err("Windows Crypto API (SHA256) unavailable.".into());
        }
        let mut hash: BCRYPT_HASH_HANDLE = null_mut();
        let st_create = unsafe { BCryptCreateHash(alg, &mut hash, null_mut(), 0, null(), 0, 0) };
        if st_create < 0 {
            unsafe { BCryptCloseAlgorithmProvider(alg, 0); }
            return Err("Failed to initialize SHA-256 verifier.".into());
        }
        let mut digest = [0u8; 32];
        let mut ok = true;
        for chunk in bytes.chunks(1024 * 1024) {
            if unsafe { BCryptHashData(hash, chunk.as_ptr(), chunk.len() as u32, 0) } < 0 {
                ok = false;
                break;
            }
        }
        if ok && unsafe { BCryptFinishHash(hash, digest.as_mut_ptr(), digest.len() as u32, 0) } < 0 {
            ok = false;
        }
        unsafe {
            BCryptDestroyHash(hash);
            BCryptCloseAlgorithmProvider(alg, 0);
        }
        if !ok {
            return Err("SHA-256 calculation failed.".into());
        }
        let mut hex = String::with_capacity(64);
        for b in digest {
            hex.push_str(&format!("{:02x}", b));
        }
        Ok(hex)
    }

    fn ct_eq(a: &[u8], b: &[u8]) -> bool {
        if a.len() != b.len() {
            return false;
        }
        let mut diff = 0u8;
        for (&x, &y) in a.iter().zip(b.iter()) {
            diff |= x ^ y;
        }
        diff == 0
    }

    fn download_installer(hwnd: HWND, url_path: &str, dest: &Path, version: &str) -> Result<(), String> {
        let (_s, _c, req, total) = open_https_request(url_path)?;
        if total > MAX_INSTALLER_BYTES {
            return Err("Installer file exceeds safety size cap.".into());
        }
        let mut file = File::create(dest).map_err(|e| format!("Cannot create temp file: {}", e))?;
        let mut buf = [0u8; 32768];
        let mut written: u64 = 0;
        let mut last_pct: u32 = 999;

        loop {
            let mut avail: u32 = 0;
            if unsafe { WinHttpQueryDataAvailable(req.0, &mut avail) } == 0 {
                return Err("Download interrupted.".into());
            }
            if avail == 0 {
                break;
            }
            let to_read = (avail as usize).min(buf.len()) as u32;
            let mut read: u32 = 0;
            if unsafe { WinHttpReadData(req.0, buf.as_mut_ptr().cast(), to_read, &mut read) } == 0 {
                return Err("Failed to read installer stream.".into());
            }
            if read == 0 {
                break;
            }
            written += read as u64;
            if written > MAX_INSTALLER_BYTES {
                return Err("Installer exceeded maximum allowed size.".into());
            }
            file.write_all(&buf[..read as usize])
                .map_err(|e| format!("Disk write error: {}", e))?;

            let pct = if total > 0 {
                12 + ((written * 72) / total).min(72) as u32
            } else {
                50
            };
            if pct != last_pct {
                last_pct = pct;
                let metrics = if total > 0 {
                    format!(
                        "{:.1} / {:.1} MB",
                        written as f64 / (1024.0 * 1024.0),
                        total as f64 / (1024.0 * 1024.0)
                    )
                } else {
                    format!("{:.1} MB", written as f64 / (1024.0 * 1024.0))
                };
                set_ui(
                    hwnd,
                    None,
                    &format!("Downloading RimeLauncher v{}...", version),
                    &metrics,
                    pct,
                );
            }
        }
        file.flush().map_err(|e| format!("Flush error: {}", e))?;
        Ok(())
    }

    fn spawn_and_wait(exe: &Path, args: &str) -> Result<u32, String> {
        let mut cmd_w = wide(&format!("\"{}\" {}", exe.display(), args));
        let mut si: STARTUPINFOW = unsafe { core::mem::zeroed() };
        si.cb = core::mem::size_of::<STARTUPINFOW>() as u32;
        let mut pi: PROCESS_INFORMATION = unsafe { core::mem::zeroed() };
        let ok = unsafe {
            CreateProcessW(
                null(),
                cmd_w.as_mut_ptr(),
                null_mut(),
                null_mut(),
                0,
                0,
                null_mut(),
                null(),
                &si,
                &mut pi,
            )
        };
        if ok == 0 {
            return Err("Failed to start RimeLauncher installer.".into());
        }
        unsafe {
            WaitForSingleObject(pi.h_process, INFINITE);
        }
        let mut code: u32 = 1;
        unsafe {
            GetExitCodeProcess(pi.h_process, &mut code);
            CloseHandle(pi.h_thread);
            CloseHandle(pi.h_process);
        }
        Ok(code)
    }

    fn launch_installed_app() {
        let Some(local_app_data) = std::env::var_os("LOCALAPPDATA") else {
            return;
        };
        let base = PathBuf::from(local_app_data).join("RimeLauncher");
        let candidates = [base.join("rimelauncher.exe"), base.join("RimeLauncher.exe")];
        for exe in candidates {
            if exe.is_file() {
                let mut cmd_w = wide(&format!("\"{}\"", exe.display()));
                let mut si: STARTUPINFOW = unsafe { core::mem::zeroed() };
                si.cb = core::mem::size_of::<STARTUPINFOW>() as u32;
                let mut pi: PROCESS_INFORMATION = unsafe { core::mem::zeroed() };
                let ok = unsafe {
                    CreateProcessW(
                        null(),
                        cmd_w.as_mut_ptr(),
                        null_mut(),
                        null_mut(),
                        0,
                        0,
                        null_mut(),
                        null(),
                        &si,
                        &mut pi,
                    )
                };
                if ok != 0 {
                    unsafe {
                        CloseHandle(pi.h_thread);
                        CloseHandle(pi.h_process);
                    }
                    return;
                }
            }
        }
    }

    fn worker(hwnd: HWND) -> Result<(), String> {
        set_ui(hwnd, None, "Checking latest release...", "rimelauncher.vercel.app", 8);
        let manifest = https_get_string(MANIFEST_PATH)?;
        let version = extract_json_str(&manifest, "version")
            .ok_or_else(|| "Invalid release manifest (missing version).".to_string())?;
        let dl_url = parse_windows_url(&manifest)
            .ok_or_else(|| "No Windows installer found in release manifest.".to_string())?;
        if !dl_url.starts_with(ALLOWED_URL_PREFIX) {
            return Err("Blocked untrusted download URL.".into());
        }
        let dl_path = &dl_url[format!("https://{}", HOST).len()..];

        set_ui(hwnd, Some(&format!("v{}", version)), "Checking package checksum...", "", 12);
        let sums = https_get_string(CHECKSUM_PATH)?;
        let expected_sha = parse_expected_sha256(&sums, SETUP_FILENAME)
            .ok_or_else(|| "Missing SHA-256 checksum for Windows installer.".to_string())?;

        let temp_path = std::env::temp_dir().join(format!("RimeLauncher-setup-{}.exe", version));
        let _ = fs::remove_file(&temp_path);
        download_installer(hwnd, dl_path, &temp_path, &version)?;

        set_ui(hwnd, None, "Verifying download...", "Checking integrity", 86);
        let actual_sha = sha256_file(&temp_path)?;
        if !ct_eq(actual_sha.as_bytes(), expected_sha.as_bytes()) {
            let _ = fs::remove_file(&temp_path);
            return Err("Downloaded installer failed integrity verification.".into());
        }

        set_ui(hwnd, None, &format!("Installing RimeLauncher v{}...", version), "Almost ready", 92);
        let exit_code = spawn_and_wait(&temp_path, "/S")?;
        let _ = fs::remove_file(&temp_path);
        if exit_code != 0 {
            return Err(format!("Installer exited with code {}.", exit_code));
        }

        set_ui(hwnd, None, "Launching RimeLauncher...", "Done", 100);
        launch_installed_app();
        Ok(())
    }

    pub fn run() {
        unsafe {
            let h_inst = GetModuleHandleW(null());
            let cls_name = wide("SnowyBootstrapClass");
            let wnd_name = wide("RimeLauncher Setup");

            let wc = WNDCLASSEXW {
                cb_size: core::mem::size_of::<WNDCLASSEXW>() as u32,
                style: 0,
                lpfn_wnd_proc: wnd_proc,
                cb_cls_extra: 0,
                cb_wnd_extra: 0,
                h_instance: h_inst,
                h_icon: LoadIconW(h_inst, 1usize as *const u16),
                h_cursor: LoadCursorW(null_mut(), IDC_ARROW as *const u16),
                hbr_background: null_mut(),
                lpsz_menu_name: null(),
                lpsz_class_name: cls_name.as_ptr(),
                h_icon_sm: LoadIconW(h_inst, 1usize as *const u16),
            };
            RegisterClassExW(&wc);

            let sx = GetSystemMetrics(SM_CXSCREEN);
            let sy = GetSystemMetrics(SM_CYSCREEN);
            let x = (sx - WIN_W) / 2;
            let y = (sy - WIN_H) / 2;

            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_APPWINDOW,
                cls_name.as_ptr(),
                wnd_name.as_ptr(),
                WS_POPUP | WS_VISIBLE,
                x,
                y,
                WIN_W,
                WIN_H,
                null_mut(),
                null_mut(),
                h_inst,
                null_mut(),
            );
            if hwnd.is_null() {
                return;
            }
            ShowWindow(hwnd, SW_SHOW);
            UpdateWindow(hwnd);

            let hwnd_val = hwnd as usize;
            thread::spawn(move || {
                let h = hwnd_val as HWND;
                match worker(h) {
                    Ok(()) => {
                        PostMessageW(h, WM_APP_DONE, 0, 0);
                    }
                    Err(e) => {
                        if let Ok(mut st) = ui_state().lock() {
                            st.error = Some(e);
                        }
                        PostMessageW(h, WM_APP_ERROR, 0, 0);
                    }
                }
            });

            let mut msg: MSG = core::mem::zeroed();
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}
