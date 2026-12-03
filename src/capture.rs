use std::path::Path;

use anyhow::Result;

#[derive(Debug, Clone)]
pub struct WindowInfo {
    pub title: String,
    pub width: u32,
    pub height: u32,
}

#[cfg(windows)]
pub fn enable_windows_vt() {
    use windows_sys::Win32::System::Console::{
        GetConsoleMode, GetStdHandle, SetConsoleMode, SetConsoleOutputCP,
        ENABLE_VIRTUAL_TERMINAL_PROCESSING, STD_OUTPUT_HANDLE,
    };
    use windows_sys::Win32::UI::HiDpi::{
        SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    };

    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = SetConsoleOutputCP(65001);
        let handle = GetStdHandle(STD_OUTPUT_HANDLE);
        if !handle.is_null() {
            let mut mode: u32 = 0;
            if GetConsoleMode(handle, &mut mode) != 0 {
                let _ = SetConsoleMode(handle, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING);
            }
        }
    }
}

#[cfg(not(windows))]
pub fn enable_windows_vt() {}

#[cfg(windows)]
fn is_window_cloaked(hwnd: windows_sys::Win32::Foundation::HWND) -> bool {
    use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};

    let mut cloaked: u32 = 0;
    let hr = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED as u32,
            (&mut cloaked as *mut u32) as *mut _,
            std::mem::size_of::<u32>() as u32,
        )
    };
    hr == 0 && cloaked != 0
}

#[cfg(windows)]
fn get_window_bounds(
    hwnd: windows_sys::Win32::Foundation::HWND,
) -> Option<windows_sys::Win32::Foundation::RECT> {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
    use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect;

    let mut rect = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    let hr = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS as u32,
            (&mut rect as *mut RECT) as *mut _,
            std::mem::size_of::<RECT>() as u32,
        )
    };
    if hr == 0 && rect.right > rect.left && rect.bottom > rect.top {
        return Some(rect);
    }
    if unsafe { GetWindowRect(hwnd, &mut rect) } != 0
        && rect.right > rect.left
        && rect.bottom > rect.top
    {
        return Some(rect);
    }
    None
}

#[cfg(windows)]
pub fn list_visible_windows() -> Result<Vec<WindowInfo>> {
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextLengthW, GetWindowTextW, IsIconic, IsWindowVisible,
    };

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 || is_window_cloaked(hwnd) {
            return 1;
        }
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return 1;
        }
        let mut buf = vec![0u16; (len + 1) as usize];
        let copied = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        if copied <= 0 {
            return 1;
        }
        let title = String::from_utf16_lossy(&buf[..copied as usize]);
        let Some(rect) = get_window_bounds(hwnd) else {
            return 1;
        };
        let w = (rect.right - rect.left).max(0) as u32;
        let h = (rect.bottom - rect.top).max(0) as u32;
        if w >= 120 && h >= 80 {
            let list = &mut *(lparam as *mut Vec<WindowInfo>);
            list.push(WindowInfo {
                title,
                width: w,
                height: h,
            });
        }
        1
    }

    let mut out: Vec<WindowInfo> = Vec::new();
    unsafe {
        EnumWindows(
            Some(enum_proc),
            (&mut out as *mut Vec<WindowInfo>) as LPARAM,
        );
    }
    Ok(out)
}

#[cfg(not(windows))]
pub fn list_visible_windows() -> Result<Vec<WindowInfo>> {
    Ok(Vec::new())
}

/// Remove stale `*.png` files from `frames_dir` before a new recording so shorter clips
/// never inherit old frames from a previous session.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn clean_stale_frames(frames_dir: &Path) -> Result<()> {
    if !frames_dir.exists() {
        return Ok(());
    }
    for entry in std::fs::read_dir(frames_dir)? {
        let entry = entry?;
        let path = entry.path();
        if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
        {
            let _ = std::fs::remove_file(path);
        }
    }
    Ok(())
}

#[cfg(windows)]
static STOP_RECORDING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(windows)]
unsafe extern "system" fn ctrl_c_handler(_ctrl_type: u32) -> windows_sys::Win32::Foundation::BOOL {
    STOP_RECORDING.store(true, std::sync::atomic::Ordering::SeqCst);
    1
}

/// Map a Windows virtual-key code into a human-readable key label.
/// Returns `(label, is_navigation_or_fn)`:
/// - Navigation/function keys (`Enter`, `Esc`, `Tab`, `Backspace`, `F1`-`F12`, arrows) are
///   always eligible for foreground-scoped keystroke capture.
/// - Alphanumeric/symbol keys are ONLY captured when a modifier (`Ctrl`/`Alt`/`Win`) is held,
///   unless `record_typing` is explicitly enabled.
#[cfg(windows)]
fn vk_to_label(vk: i32) -> Option<(&'static str, bool)> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;

    match vk as u16 {
        VK_RETURN => Some(("Enter", true)),
        VK_ESCAPE => Some(("Esc", true)),
        VK_TAB => Some(("Tab", true)),
        VK_BACK => Some(("Backspace", true)),
        VK_DELETE => Some(("Del", true)),
        VK_INSERT => Some(("Ins", true)),
        VK_HOME => Some(("Home", true)),
        VK_END => Some(("End", true)),
        VK_PRIOR => Some(("PgUp", true)),
        VK_NEXT => Some(("PgDn", true)),
        VK_LEFT => Some(("Left", true)),
        VK_RIGHT => Some(("Right", true)),
        VK_UP => Some(("Up", true)),
        VK_DOWN => Some(("Down", true)),
        VK_F1 => Some(("F1", true)),
        VK_F2 => Some(("F2", true)),
        VK_F3 => Some(("F3", true)),
        VK_F4 => Some(("F4", true)),
        VK_F5 => Some(("F5", true)),
        VK_F6 => Some(("F6", true)),
        VK_F7 => Some(("F7", true)),
        VK_F8 => Some(("F8", true)),
        VK_F9 => Some(("F9", true)),
        VK_F10 => Some(("F10", true)),
        VK_F11 => Some(("F11", true)),
        VK_F12 => Some(("F12", true)),
        VK_SPACE => Some(("Space", false)),
        0x30 => Some(("0", false)),
        0x31 => Some(("1", false)),
        0x32 => Some(("2", false)),
        0x33 => Some(("3", false)),
        0x34 => Some(("4", false)),
        0x35 => Some(("5", false)),
        0x36 => Some(("6", false)),
        0x37 => Some(("7", false)),
        0x38 => Some(("8", false)),
        0x39 => Some(("9", false)),
        0x41 => Some(("A", false)),
        0x42 => Some(("B", false)),
        0x43 => Some(("C", false)),
        0x44 => Some(("D", false)),
        0x45 => Some(("E", false)),
        0x46 => Some(("F", false)),
        0x47 => Some(("G", false)),
        0x48 => Some(("H", false)),
        0x49 => Some(("I", false)),
        0x4A => Some(("J", false)),
        0x4B => Some(("K", false)),
        0x4C => Some(("L", false)),
        0x4D => Some(("M", false)),
        0x4E => Some(("N", false)),
        0x4F => Some(("O", false)),
        0x50 => Some(("P", false)),
        0x51 => Some(("Q", false)),
        0x52 => Some(("R", false)),
        0x53 => Some(("S", false)),
        0x54 => Some(("T", false)),
        0x55 => Some(("U", false)),
        0x56 => Some(("V", false)),
        0x57 => Some(("W", false)),
        0x58 => Some(("X", false)),
        0x59 => Some(("Y", false)),
        0x5A => Some(("Z", false)),
        VK_OEM_PLUS => Some(("+", false)),
        VK_OEM_MINUS => Some(("-", false)),
        VK_OEM_COMMA => Some((",", false)),
        VK_OEM_PERIOD => Some((".", false)),
        VK_OEM_2 => Some(("/", false)),
        VK_OEM_3 => Some(("`", false)),
        VK_OEM_4 => Some(("[", false)),
        VK_OEM_6 => Some(("]", false)),
        _ => None,
    }
}

#[cfg(windows)]
fn format_shortcut(ctrl: bool, alt: bool, shift: bool, win: bool, base: &str) -> String {
    let mut parts: Vec<&str> = Vec::with_capacity(5);
    if ctrl {
        parts.push("Ctrl");
    }
    if alt {
        parts.push("Alt");
    }
    if shift {
        parts.push("Shift");
    }
    if win {
        parts.push("Win");
    }
    parts.push(base);
    parts.join(" + ")
}

#[cfg(windows)]
pub fn record_window_session(
    window_substr: &str,
    duration_secs: f32,
    fps: u32,
    record_typing: bool,
    out_dir: &Path,
) -> Result<usize> {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{mpsc, Arc};
    use std::thread;
    use std::time::{Duration, Instant};

    use anyhow::{anyhow, bail};
    use image::RgbaImage;
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, POINT};
    use windows_sys::Win32::Graphics::Gdi::{
        CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetWindowDC,
        ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP,
        HDC, HGDIOBJ,
    };
    use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, VK_CONTROL, VK_LBUTTON, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetCursorPos, GetForegroundWindow, GetWindowTextLengthW, GetWindowTextW,
        IsIconic, IsWindow, IsWindowVisible,
    };

    #[link(name = "user32")]
    extern "system" {
        fn PrintWindow(hwnd: HWND, hdc: HDC, nflags: u32) -> BOOL;
    }

    use crate::telemetry::{EventKind, InputEvent, SessionData, SessionMeta};

    // RAII guards to ensure zero GDI handle leaks on any error path
    struct WindowDcGuard(HWND, HDC);
    impl Drop for WindowDcGuard {
        fn drop(&mut self) {
            if !self.1.is_null() {
                unsafe {
                    ReleaseDC(self.0, self.1);
                }
            }
        }
    }
    struct MemDcGuard(HDC);
    impl Drop for MemDcGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    DeleteDC(self.0);
                }
            }
        }
    }
    struct BitmapGuard(HBITMAP);
    impl Drop for BitmapGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    DeleteObject(self.0 as HGDIOBJ);
                }
            }
        }
    }
    struct SelectGuard(HDC, HGDIOBJ);
    impl Drop for SelectGuard {
        fn drop(&mut self) {
            if !self.0.is_null() && !self.1.is_null() {
                unsafe {
                    SelectObject(self.0, self.1);
                }
            }
        }
    }

    if !duration_secs.is_finite() || duration_secs <= 0.0 {
        bail!("--duration must be a positive finite number");
    }
    if fps == 0 {
        bail!("--fps must be >= 1");
    }

    struct FindCtx {
        needle: String,
        found: Option<(HWND, String)>,
    }

    unsafe extern "system" fn find_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 || is_window_cloaked(hwnd) {
            return 1;
        }
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return 1;
        }
        let mut buf = vec![0u16; (len + 1) as usize];
        let copied = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        if copied <= 0 {
            return 1;
        }
        let title = String::from_utf16_lossy(&buf[..copied as usize]);
        let ctx = &mut *(lparam as *mut FindCtx);
        if title.to_ascii_lowercase().contains(&ctx.needle) {
            ctx.found = Some((hwnd, title));
            return 0;
        }
        1
    }

    let mut ctx = FindCtx {
        needle: window_substr.to_ascii_lowercase(),
        found: None,
    };
    unsafe {
        EnumWindows(Some(find_proc), (&mut ctx as *mut FindCtx) as LPARAM);
    }

    let (hwnd, title) = ctx
        .found
        .ok_or_else(|| anyhow!("no visible window matching `{}` found", window_substr))?;

    let frames_dir = out_dir.join("frames");
    fs::create_dir_all(&frames_dir)?;
    clean_stale_frames(&frames_dir)?;

    STOP_RECORDING.store(false, Ordering::SeqCst);
    unsafe {
        let _ = SetConsoleCtrlHandler(Some(ctrl_c_handler), 1);
    }

    let fps = fps.clamp(1, 30);
    let total_frames = ((duration_secs.max(0.5) * fps as f32).round() as usize).max(2);
    let frame_period = Duration::from_secs_f64(1.0 / (fps as f64));
    let started = Instant::now();

    // Background PNG writer channel (decouples PNG compression from capture timing)
    let (tx, rx) = mpsc::sync_channel::<(PathBuf, RgbaImage)>(8);
    let writer_handle = thread::spawn(move || -> Result<()> {
        while let Ok((path, img)) = rx.recv() {
            img.save(&path)?;
        }
        Ok(())
    });

    // Dedicated 120 Hz foreground-scoped input telemetry thread (mouse + shortcuts/navigation keys)
    let input_stop = Arc::new(AtomicBool::new(false));
    let input_stop_clone = Arc::clone(&input_stop);
    let hwnd_raw = hwnd as usize;
    let input_handle = thread::spawn(move || -> Vec<InputEvent> {
        let target_hwnd = hwnd_raw as HWND;
        let mut events: Vec<InputEvent> = Vec::new();
        let mut prev_lbutton = false;
        let mut prev_keys = [false; 256];
        let mut last_move_ms: u64 = 0;

        // Seed initial key states so keys already held at start do not fire spurious events
        for (vk, slot) in prev_keys.iter_mut().enumerate().skip(1) {
            let state = unsafe { GetAsyncKeyState(vk as i32) as u16 };
            *slot = (state & 0x8000) != 0;
        }

        while !input_stop_clone.load(Ordering::Relaxed) && !STOP_RECORDING.load(Ordering::Relaxed) {
            let elapsed_ms = started.elapsed().as_millis() as u64;
            let fg = unsafe { GetForegroundWindow() };

            if fg == target_hwnd {
                if let Some(rect) = get_window_bounds(target_hwnd) {
                    let w = (rect.right - rect.left).max(1) as f32;
                    let h = (rect.bottom - rect.top).max(1) as f32;

                    // Mouse position & left-click
                    let mut pt = POINT { x: 0, y: 0 };
                    let down = unsafe {
                        let _ = GetCursorPos(&mut pt);
                        (GetAsyncKeyState(VK_LBUTTON as i32) as u16 & 0x8000) != 0
                    };
                    if pt.x >= rect.left
                        && pt.x <= rect.right
                        && pt.y >= rect.top
                        && pt.y <= rect.bottom
                    {
                        let nx = ((pt.x - rect.left) as f32 / w).clamp(0.0, 1.0);
                        let ny = ((pt.y - rect.top) as f32 / h).clamp(0.0, 1.0);
                        if down && !prev_lbutton {
                            events.push(InputEvent {
                                time_ms: elapsed_ms,
                                x: nx,
                                y: ny,
                                kind: EventKind::Click,
                                zoom: None,
                                key: None,
                            });
                            last_move_ms = elapsed_ms;
                        } else if elapsed_ms.saturating_sub(last_move_ms) >= 32 {
                            events.push(InputEvent {
                                time_ms: elapsed_ms,
                                x: nx,
                                y: ny,
                                kind: EventKind::Move,
                                zoom: None,
                                key: None,
                            });
                            last_move_ms = elapsed_ms;
                        }
                    }
                    prev_lbutton = down;

                    // Modifiers
                    let ctrl =
                        unsafe { (GetAsyncKeyState(VK_CONTROL as i32) as u16 & 0x8000) != 0 };
                    let alt = unsafe { (GetAsyncKeyState(VK_MENU as i32) as u16 & 0x8000) != 0 };
                    let shift = unsafe { (GetAsyncKeyState(VK_SHIFT as i32) as u16 & 0x8000) != 0 };
                    let win = unsafe {
                        ((GetAsyncKeyState(VK_LWIN as i32) as u16 & 0x8000) != 0)
                            || ((GetAsyncKeyState(VK_RWIN as i32) as u16 & 0x8000) != 0)
                    };
                    let has_shortcut_mod = ctrl || alt || win;

                    // Foreground-scoped shortcut & navigation keystroke sampling
                    for (vk, was_down) in prev_keys.iter_mut().enumerate().skip(1) {
                        let Some((base_label, is_nav)) = vk_to_label(vk as i32) else {
                            continue;
                        };
                        let is_down = unsafe { (GetAsyncKeyState(vk as i32) as u16 & 0x8000) != 0 };
                        if is_down && !*was_down && (is_nav || has_shortcut_mod || record_typing) {
                            let label = format_shortcut(ctrl, alt, shift, win, base_label);
                            events.push(InputEvent {
                                time_ms: elapsed_ms,
                                x: 0.5,
                                y: 0.5,
                                kind: EventKind::Key,
                                zoom: None,
                                key: Some(label),
                            });
                        }
                        *was_down = is_down;
                    }
                }
            } else {
                prev_lbutton = false;
            }

            thread::sleep(Duration::from_millis(8)); // ~120 Hz
        }

        events
    });

    let mut frame_times_ms: Vec<u64> = Vec::with_capacity(total_frames);
    let mut rec_w = 0u32;
    let mut rec_h = 0u32;
    let mut captured_count = 0usize;

    for idx in 0..total_frames {
        if STOP_RECORDING.load(Ordering::Relaxed) {
            break;
        }
        let tick_start = Instant::now();

        unsafe {
            if IsWindow(hwnd) == 0 {
                break;
            }
            if IsIconic(hwnd) != 0 || is_window_cloaked(hwnd) {
                if let Some(rem) = frame_period.checked_sub(tick_start.elapsed()) {
                    thread::sleep(rem);
                }
                continue;
            }
        }

        let Some(rect) = get_window_bounds(hwnd) else {
            break;
        };
        let w = (rect.right - rect.left).max(1) as u32;
        let h = (rect.bottom - rect.top).max(1) as u32;
        rec_w = w;
        rec_h = h;

        let elapsed_ms = started.elapsed().as_millis() as u64;

        let img_res: Result<RgbaImage> = unsafe {
            let hwnd_dc = GetWindowDC(hwnd);
            if hwnd_dc.is_null() {
                Err(anyhow!("GetWindowDC returned null"))
            } else {
                let _wnd_dc = WindowDcGuard(hwnd, hwnd_dc);
                let mem_dc = CreateCompatibleDC(hwnd_dc);
                if mem_dc.is_null() {
                    Err(anyhow!("CreateCompatibleDC returned null"))
                } else {
                    let _mem = MemDcGuard(mem_dc);
                    let bmp = CreateCompatibleBitmap(hwnd_dc, w as i32, h as i32);
                    if bmp.is_null() {
                        Err(anyhow!("CreateCompatibleBitmap returned null"))
                    } else {
                        let _bmp = BitmapGuard(bmp);
                        let old = SelectObject(mem_dc, bmp as HGDIOBJ);
                        if old.is_null() {
                            Err(anyhow!("SelectObject failed"))
                        } else {
                            let _sel = SelectGuard(mem_dc, old);
                            let ok = PrintWindow(hwnd, mem_dc, 2);
                            if ok == 0 {
                                let _ = PrintWindow(hwnd, mem_dc, 0);
                            }

                            let mut bmi: BITMAPINFO = std::mem::zeroed();
                            bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
                            bmi.bmiHeader.biWidth = w as i32;
                            bmi.bmiHeader.biHeight = -(h as i32);
                            bmi.bmiHeader.biPlanes = 1;
                            bmi.bmiHeader.biBitCount = 32;
                            bmi.bmiHeader.biCompression = BI_RGB;

                            let mut bgra = vec![0u8; (w as usize) * (h as usize) * 4];
                            let scanlines = GetDIBits(
                                mem_dc,
                                bmp,
                                0,
                                h,
                                bgra.as_mut_ptr() as *mut _,
                                &mut bmi,
                                DIB_RGB_COLORS,
                            );
                            if scanlines == 0 {
                                Err(anyhow!("GetDIBits failed"))
                            } else {
                                for px in bgra.chunks_exact_mut(4) {
                                    px.swap(0, 2);
                                    px[3] = 255;
                                }
                                RgbaImage::from_raw(w, h, bgra)
                                    .ok_or_else(|| anyhow!("failed to build frame image"))
                            }
                        }
                    }
                }
            }
        };

        let img = img_res?;
        let frame_path = frames_dir.join(format!("frame_{:06}.png", captured_count));
        if tx.send((frame_path, img)).is_err() {
            bail!("background PNG writer stopped unexpectedly");
        }
        frame_times_ms.push(elapsed_ms);
        captured_count += 1;

        if idx + 1 < total_frames {
            if let Some(rem) = frame_period.checked_sub(tick_start.elapsed()) {
                thread::sleep(rem);
            }
        }
    }

    // Shut down input sampler & flush background PNG writer
    input_stop.store(true, Ordering::SeqCst);
    drop(tx);
    let events = input_handle.join().unwrap_or_default();
    match writer_handle.join() {
        Ok(res) => res?,
        Err(_) => bail!("PNG writer thread panicked"),
    }

    unsafe {
        let _ = SetConsoleCtrlHandler(Some(ctrl_c_handler), 0);
    }

    let session = SessionData {
        meta: SessionMeta {
            fps,
            width: rec_w,
            height: rec_h,
            window_title: title,
        },
        frame_times_ms,
        events,
    };
    session.save(out_dir)?;
    Ok(captured_count)
}

#[cfg(not(windows))]
pub fn record_window_session(
    _window_substr: &str,
    _duration_secs: f32,
    _fps: u32,
    _record_typing: bool,
    _out_dir: &Path,
) -> Result<usize> {
    anyhow::bail!(
        "native live window recording is currently implemented for Windows (Win32 PrintWindow); \
         on macOS/Linux pass any directory of `frames/*.png` + `events.json` to `readmeclip render`"
    )
}
