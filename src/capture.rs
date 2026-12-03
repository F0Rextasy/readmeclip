use std::path::Path;

use anyhow::{bail, Context, Result};

#[derive(Debug, Clone)]
pub struct WindowInfo {
    pub title: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaptureRegion {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptureTarget {
    Window(String),
    Region(CaptureRegion),
    Fullscreen,
}

impl CaptureTarget {
    pub fn display_label(&self) -> String {
        match self {
            CaptureTarget::Window(w) => format!("window matching `{}`", w),
            CaptureTarget::Region(r) => {
                format!("region {}x{} at ({},{})", r.width, r.height, r.x, r.y)
            }
            CaptureTarget::Fullscreen => "fullscreen display".to_string(),
        }
    }
}

/// Parse `--region x,y,w,h` into a validated `CaptureRegion`.
pub fn parse_region(spec: &str) -> Result<CaptureRegion> {
    let parts: Vec<&str> = spec.split(',').map(str::trim).collect();
    if parts.len() != 4 {
        bail!(
            "invalid --region `{}`: expected `x,y,w,h` (four comma-separated integers)",
            spec
        );
    }
    let x: i32 = parts[0]
        .parse()
        .with_context(|| format!("invalid --region x coordinate `{}`", parts[0]))?;
    let y: i32 = parts[1]
        .parse()
        .with_context(|| format!("invalid --region y coordinate `{}`", parts[1]))?;
    let width: u32 = parts[2]
        .parse()
        .with_context(|| format!("invalid --region width `{}`", parts[2]))?;
    let height: u32 = parts[3]
        .parse()
        .with_context(|| format!("invalid --region height `{}`", parts[3]))?;

    if width == 0 || height == 0 {
        bail!("--region width and height must both be > 0");
    }
    if width > 16384 || height > 16384 {
        bail!(
            "--region dimensions {}x{} exceed maximum supported 16384x16384",
            width,
            height
        );
    }
    Ok(CaptureRegion {
        x,
        y,
        width,
        height,
    })
}

/// Resolve mutually exclusive `--window`, `--region`, and `--fullscreen` capture options.
pub fn resolve_capture_target(
    window: Option<String>,
    region: Option<String>,
    fullscreen: bool,
) -> Result<CaptureTarget> {
    let count =
        usize::from(window.is_some()) + usize::from(region.is_some()) + usize::from(fullscreen);
    if count == 0 {
        bail!(
            "specify one capture target: `--window <title>`, `--region x,y,w,h`, or `--fullscreen`"
        );
    }
    if count > 1 {
        bail!("--window, --region, and --fullscreen are mutually exclusive; specify only one");
    }
    if let Some(w) = window {
        if w.trim().is_empty() {
            bail!("--window must not be empty");
        }
        Ok(CaptureTarget::Window(w))
    } else if let Some(r) = region {
        Ok(CaptureTarget::Region(parse_region(&r)?))
    } else {
        Ok(CaptureTarget::Fullscreen)
    }
}

/// Remove stale `*.png` files from `frames_dir` before a new recording or import so shorter
/// sessions never inherit old frames from a previous run.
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

// ============================================================================
// Windows Native Backend (Win32 PrintWindow / BitBlt + 120 Hz Input Telemetry)
// ============================================================================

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

#[cfg(windows)]
static STOP_RECORDING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(windows)]
unsafe extern "system" fn ctrl_c_handler(_ctrl_type: u32) -> windows_sys::Win32::Foundation::BOOL {
    STOP_RECORDING.store(true, std::sync::atomic::Ordering::SeqCst);
    1
}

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
        VK_LEFT => Some(("←", true)),
        VK_RIGHT => Some(("→", true)),
        VK_UP => Some(("↑", true)),
        VK_DOWN => Some(("↓", true)),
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
pub fn record_session(
    target: &CaptureTarget,
    duration_secs: f32,
    fps: u32,
    record_typing: bool,
    out_dir: &Path,
) -> Result<usize> {
    match target {
        CaptureTarget::Window(substr) => {
            record_windows_window(substr, duration_secs, fps, record_typing, out_dir)
        }
        CaptureTarget::Region(region) => {
            record_windows_screen_rect(Some(*region), duration_secs, fps, record_typing, out_dir)
        }
        CaptureTarget::Fullscreen => {
            record_windows_screen_rect(None, duration_secs, fps, record_typing, out_dir)
        }
    }
}

#[cfg(windows)]
fn record_windows_screen_rect(
    region: Option<CaptureRegion>,
    duration_secs: f32,
    fps: u32,
    record_typing: bool,
    out_dir: &Path,
) -> Result<usize> {
    use std::fs;
    use std::path::PathBuf;
    use std::ptr::null_mut;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{mpsc, Arc};
    use std::thread;
    use std::time::{Duration, Instant};

    use anyhow::anyhow;
    use image::RgbaImage;
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::Graphics::Gdi::{
        BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC,
        GetDIBits, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
        HBITMAP, HDC, HGDIOBJ, SRCCOPY,
    };
    use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, VK_CONTROL, VK_LBUTTON, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetCursorPos, GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN,
    };

    use crate::telemetry::{EventKind, InputEvent, SessionData, SessionMeta};

    struct ScreenDcGuard(HDC);
    impl Drop for ScreenDcGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    ReleaseDC(null_mut(), self.0);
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

    let (cap_x, cap_y, cap_w, cap_h, title) = match region {
        Some(r) => (
            r.x,
            r.y,
            r.width,
            r.height,
            format!("region_{}x{}", r.width, r.height),
        ),
        None => {
            let sw = unsafe { GetSystemMetrics(SM_CXSCREEN) }.max(1) as u32;
            let sh = unsafe { GetSystemMetrics(SM_CYSCREEN) }.max(1) as u32;
            (0, 0, sw, sh, "fullscreen".to_string())
        }
    };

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

    let (tx, rx) = mpsc::sync_channel::<(PathBuf, RgbaImage)>(8);
    let writer_handle = thread::spawn(move || -> Result<()> {
        while let Ok((path, img)) = rx.recv() {
            img.save(&path)?;
        }
        Ok(())
    });

    // 120 Hz cursor/click/shortcut input sampler scoped to the capture rectangle
    let input_stop = Arc::new(AtomicBool::new(false));
    let input_stop_clone = Arc::clone(&input_stop);
    let input_handle = thread::spawn(move || -> Vec<InputEvent> {
        let mut events: Vec<InputEvent> = Vec::new();
        let mut prev_lbutton = false;
        let mut prev_keys = [false; 256];
        let mut last_move_ms: u64 = 0;

        for (vk, slot) in prev_keys.iter_mut().enumerate().skip(1) {
            let state = unsafe { GetAsyncKeyState(vk as i32) as u16 };
            *slot = (state & 0x8000) != 0;
        }

        let right = cap_x.saturating_add(cap_w as i32);
        let bottom = cap_y.saturating_add(cap_h as i32);

        while !input_stop_clone.load(Ordering::Relaxed) && !STOP_RECORDING.load(Ordering::Relaxed) {
            let elapsed_ms = started.elapsed().as_millis() as u64;
            let mut pt = POINT { x: 0, y: 0 };
            let down = unsafe {
                let _ = GetCursorPos(&mut pt);
                (GetAsyncKeyState(VK_LBUTTON as i32) as u16 & 0x8000) != 0
            };

            if pt.x >= cap_x && pt.x <= right && pt.y >= cap_y && pt.y <= bottom {
                let nx = ((pt.x - cap_x) as f32 / (cap_w as f32)).clamp(0.0, 1.0);
                let ny = ((pt.y - cap_y) as f32 / (cap_h as f32)).clamp(0.0, 1.0);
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

            let ctrl = unsafe { (GetAsyncKeyState(VK_CONTROL as i32) as u16 & 0x8000) != 0 };
            let alt = unsafe { (GetAsyncKeyState(VK_MENU as i32) as u16 & 0x8000) != 0 };
            let shift = unsafe { (GetAsyncKeyState(VK_SHIFT as i32) as u16 & 0x8000) != 0 };
            let win = unsafe {
                ((GetAsyncKeyState(VK_LWIN as i32) as u16 & 0x8000) != 0)
                    || ((GetAsyncKeyState(VK_RWIN as i32) as u16 & 0x8000) != 0)
            };
            let has_shortcut_mod = ctrl || alt || win;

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

            thread::sleep(Duration::from_millis(8));
        }

        events
    });

    let mut frame_times_ms: Vec<u64> = Vec::with_capacity(total_frames);
    let mut captured_count = 0usize;

    for idx in 0..total_frames {
        if STOP_RECORDING.load(Ordering::Relaxed) {
            break;
        }
        let tick_start = Instant::now();
        let elapsed_ms = started.elapsed().as_millis() as u64;

        let img_res: Result<RgbaImage> = unsafe {
            let screen_dc = GetDC(null_mut());
            if screen_dc.is_null() {
                Err(anyhow!("GetDC(NULL) returned null"))
            } else {
                let _sdc = ScreenDcGuard(screen_dc);
                let mem_dc = CreateCompatibleDC(screen_dc);
                if mem_dc.is_null() {
                    Err(anyhow!("CreateCompatibleDC returned null"))
                } else {
                    let _mem = MemDcGuard(mem_dc);
                    let bmp = CreateCompatibleBitmap(screen_dc, cap_w as i32, cap_h as i32);
                    if bmp.is_null() {
                        Err(anyhow!("CreateCompatibleBitmap returned null"))
                    } else {
                        let _bmp = BitmapGuard(bmp);
                        let old = SelectObject(mem_dc, bmp as HGDIOBJ);
                        if old.is_null() {
                            Err(anyhow!("SelectObject failed"))
                        } else {
                            let _sel = SelectGuard(mem_dc, old);
                            if BitBlt(
                                mem_dc,
                                0,
                                0,
                                cap_w as i32,
                                cap_h as i32,
                                screen_dc,
                                cap_x,
                                cap_y,
                                SRCCOPY,
                            ) == 0
                            {
                                Err(anyhow!("BitBlt failed"))
                            } else {
                                let mut bmi: BITMAPINFO = std::mem::zeroed();
                                bmi.bmiHeader.biSize =
                                    std::mem::size_of::<BITMAPINFOHEADER>() as u32;
                                bmi.bmiHeader.biWidth = cap_w as i32;
                                bmi.bmiHeader.biHeight = -(cap_h as i32);
                                bmi.bmiHeader.biPlanes = 1;
                                bmi.bmiHeader.biBitCount = 32;
                                bmi.bmiHeader.biCompression = BI_RGB;

                                let mut bgra = vec![0u8; (cap_w as usize) * (cap_h as usize) * 4];
                                let scanlines = GetDIBits(
                                    mem_dc,
                                    bmp,
                                    0,
                                    cap_h,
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
                                    RgbaImage::from_raw(cap_w, cap_h, bgra)
                                        .ok_or_else(|| anyhow!("failed to build frame image"))
                                }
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
            width: cap_w,
            height: cap_h,
            window_title: title,
        },
        frame_times_ms,
        events,
    };
    session.save(out_dir)?;
    Ok(captured_count)
}

#[cfg(windows)]
fn record_windows_window(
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

    use anyhow::anyhow;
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

    let (tx, rx) = mpsc::sync_channel::<(PathBuf, RgbaImage)>(8);
    let writer_handle = thread::spawn(move || -> Result<()> {
        while let Ok((path, img)) = rx.recv() {
            img.save(&path)?;
        }
        Ok(())
    });

    let input_stop = Arc::new(AtomicBool::new(false));
    let input_stop_clone = Arc::clone(&input_stop);
    let hwnd_raw = hwnd as usize;
    let input_handle = thread::spawn(move || -> Vec<InputEvent> {
        let target_hwnd = hwnd_raw as HWND;
        let mut events: Vec<InputEvent> = Vec::new();
        let mut prev_lbutton = false;
        let mut prev_keys = [false; 256];
        let mut last_move_ms: u64 = 0;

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

                    let ctrl =
                        unsafe { (GetAsyncKeyState(VK_CONTROL as i32) as u16 & 0x8000) != 0 };
                    let alt = unsafe { (GetAsyncKeyState(VK_MENU as i32) as u16 & 0x8000) != 0 };
                    let shift = unsafe { (GetAsyncKeyState(VK_SHIFT as i32) as u16 & 0x8000) != 0 };
                    let win = unsafe {
                        ((GetAsyncKeyState(VK_LWIN as i32) as u16 & 0x8000) != 0)
                            || ((GetAsyncKeyState(VK_RWIN as i32) as u16 & 0x8000) != 0)
                    };
                    let has_shortcut_mod = ctrl || alt || win;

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

            thread::sleep(Duration::from_millis(8));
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

// ============================================================================
// macOS Native Backend (/usr/sbin/screencapture + osascript window enumeration)
// ============================================================================

#[cfg(target_os = "macos")]
pub fn list_visible_windows() -> Result<Vec<WindowInfo>> {
    use std::process::Command;

    let jxa = r#"
const se = Application("System Events");
const out = [];
for (const p of se.applicationProcesses.whose({ visible: true })()) {
  const appName = p.name();
  let wins = [];
  try { wins = p.windows(); } catch (e) { continue; }
  for (const w of wins) {
    try {
      const sz = w.size();
      const title = w.name() || appName;
      if (sz[0] >= 120 && sz[1] >= 80) {
        out.push(sz[0] + "\t" + sz[1] + "\t" + appName + " - " + title);
      }
    } catch (e) {}
  }
}
out.join("\n");
"#;

    let output = match Command::new("/usr/bin/osascript")
        .args(["-l", "JavaScript", "-e", jxa])
        .output()
    {
        Ok(o) if o.status.success() => o,
        _ => return Ok(Vec::new()),
    };

    let mut windows = Vec::new();
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let mut parts = line.splitn(3, '\t');
        let (Some(ws), Some(hs), Some(title)) = (parts.next(), parts.next(), parts.next()) else {
            continue;
        };
        if let (Ok(width), Ok(height)) = (ws.trim().parse::<u32>(), hs.trim().parse::<u32>()) {
            windows.push(WindowInfo {
                title: title.trim().to_string(),
                width,
                height,
            });
        }
    }
    Ok(windows)
}

#[cfg(target_os = "macos")]
fn resolve_macos_window_region(window_substr: &str) -> Result<(CaptureRegion, String)> {
    use std::process::Command;

    let jxa = r#"
ObjC.import("stdlib");
const needle = $.getenv("READMECLIP_WINDOW_QUERY").toLowerCase();
const se = Application("System Events");
let result = "";
for (const p of se.applicationProcesses.whose({ visible: true })()) {
  const appName = p.name();
  let wins = [];
  try { wins = p.windows(); } catch (e) { continue; }
  for (const w of wins) {
    try {
      const title = (w.name() || appName);
      const label = appName + " - " + title;
      if (label.toLowerCase().includes(needle)) {
        const pos = w.position();
        const sz = w.size();
        if (sz[0] > 0 && sz[1] > 0) {
          result = pos[0] + "\t" + pos[1] + "\t" + sz[0] + "\t" + sz[1] + "\t" + label;
          break;
        }
      }
    } catch (e) {}
  }
  if (result) break;
}
result;
"#;

    let output = Command::new("/usr/bin/osascript")
        .env("READMECLIP_WINDOW_QUERY", window_substr)
        .args(["-l", "JavaScript", "-e", jxa])
        .output()
        .context("failed to run /usr/bin/osascript to locate macOS window")?;

    let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let mut parts = text.splitn(5, '\t');
    if let (Some(xs), Some(ys), Some(ws), Some(hs), Some(title)) = (
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
    ) {
        if let (Ok(x), Ok(y), Ok(width), Ok(height)) = (
            xs.trim().parse::<i32>(),
            ys.trim().parse::<i32>(),
            ws.trim().parse::<u32>(),
            hs.trim().parse::<u32>(),
        ) {
            if width > 0 && height > 0 {
                return Ok((
                    CaptureRegion {
                        x,
                        y,
                        width,
                        height,
                    },
                    title.trim().to_string(),
                ));
            }
        }
    }

    bail!(
        "no visible macOS window matching `{}` found (grant Accessibility/Screen Recording permissions or use `--region x,y,w,h` / `--fullscreen`)",
        window_substr
    )
}

#[cfg(target_os = "macos")]
pub fn record_session(
    target: &CaptureTarget,
    duration_secs: f32,
    fps: u32,
    _record_typing: bool,
    out_dir: &Path,
) -> Result<usize> {
    use std::fs;
    use std::process::Command;
    use std::thread;
    use std::time::{Duration, Instant};

    use crate::telemetry::{SessionData, SessionMeta};

    if !duration_secs.is_finite() || duration_secs <= 0.0 {
        bail!("--duration must be a positive finite number");
    }
    if fps == 0 {
        bail!("--fps must be >= 1");
    }

    let (region_opt, title) = match target {
        CaptureTarget::Fullscreen => (None, "macos-fullscreen".to_string()),
        CaptureTarget::Region(r) => (Some(*r), format!("region_{}x{}", r.width, r.height)),
        CaptureTarget::Window(substr) => {
            let (r, matched) = resolve_macos_window_region(substr)?;
            (Some(r), matched)
        }
    };

    let frames_dir = out_dir.join("frames");
    fs::create_dir_all(&frames_dir)?;
    clean_stale_frames(&frames_dir)?;

    let fps = fps.clamp(1, 30);
    let total_frames = ((duration_secs.max(0.5) * fps as f32).round() as usize).max(2);
    let frame_period = Duration::from_secs_f64(1.0 / (fps as f64));
    let started = Instant::now();

    let mut frame_times_ms: Vec<u64> = Vec::with_capacity(total_frames);
    let mut rec_w = 0u32;
    let mut rec_h = 0u32;

    for idx in 0..total_frames {
        let tick_start = Instant::now();
        let elapsed_ms = started.elapsed().as_millis() as u64;
        let frame_path = frames_dir.join(format!("frame_{:06}.png", idx));

        let mut cmd = Command::new("/usr/sbin/screencapture");
        cmd.args(["-x", "-t", "png"]);
        if let Some(r) = region_opt {
            cmd.arg("-R")
                .arg(format!("{},{},{},{}", r.x, r.y, r.width, r.height));
        }
        cmd.arg(&frame_path);

        let status = cmd
            .status()
            .context("failed to execute /usr/sbin/screencapture")?;
        if !status.success() {
            bail!(
                "/usr/sbin/screencapture failed (exit {:?}); verify macOS Screen Recording permission",
                status.code()
            );
        }

        if idx == 0 {
            if let Ok(img) = image::open(&frame_path) {
                rec_w = img.width();
                rec_h = img.height();
            }
        }
        frame_times_ms.push(elapsed_ms);

        if idx + 1 < total_frames {
            if let Some(rem) = frame_period.checked_sub(tick_start.elapsed()) {
                thread::sleep(rem);
            }
        }
    }

    let session = SessionData {
        meta: SessionMeta {
            fps,
            width: rec_w.max(1),
            height: rec_h.max(1),
            window_title: title,
        },
        frame_times_ms,
        events: Vec::new(),
    };
    session.save(out_dir)?;
    Ok(total_frames)
}

// ============================================================================
// Linux Native Backend (auto-detects grim / scrot / ImageMagick import)
// ============================================================================

#[cfg(target_os = "linux")]
#[derive(Debug, Clone, Copy)]
enum LinuxCaptureTool {
    Grim,
    Scrot,
    ImageMagickImport,
}

#[cfg(target_os = "linux")]
fn command_in_path(name: &str) -> bool {
    let Some(paths) = std::env::var_os("PATH") else {
        return false;
    };
    for dir in std::env::split_paths(&paths) {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return true;
        }
    }
    false
}

#[cfg(target_os = "linux")]
fn detect_linux_capture_tool() -> Result<LinuxCaptureTool> {
    let is_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
    if is_wayland && command_in_path("grim") {
        return Ok(LinuxCaptureTool::Grim);
    }
    if command_in_path("scrot") {
        return Ok(LinuxCaptureTool::Scrot);
    }
    if command_in_path("grim") {
        return Ok(LinuxCaptureTool::Grim);
    }
    if command_in_path("import") {
        return Ok(LinuxCaptureTool::ImageMagickImport);
    }
    bail!(
        "no Linux screen capture tool found in PATH. \
         Install `grim` (Wayland), `scrot` (X11), or `imagemagick` (`import`, X11), \
         or render an existing PNG session with `readmeclip render <session>`."
    )
}

#[cfg(target_os = "linux")]
pub fn list_visible_windows() -> Result<Vec<WindowInfo>> {
    use std::process::Command;

    if !command_in_path("wmctrl") {
        return Ok(Vec::new());
    }
    let output = match Command::new("wmctrl").arg("-lG").output() {
        Ok(o) if o.status.success() => o,
        _ => return Ok(Vec::new()),
    };

    let mut windows = Vec::new();
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 8 {
            continue;
        }
        if let (Ok(width), Ok(height)) = (cols[4].parse::<u32>(), cols[5].parse::<u32>()) {
            if width >= 120 && height >= 80 {
                let title = cols[7..].join(" ");
                windows.push(WindowInfo {
                    title,
                    width,
                    height,
                });
            }
        }
    }
    Ok(windows)
}

#[cfg(target_os = "linux")]
fn resolve_linux_window_region(window_substr: &str) -> Result<(CaptureRegion, String)> {
    use std::process::Command;

    if !command_in_path("wmctrl") {
        bail!(
            "`--window` capture on Linux requires `wmctrl` to resolve window geometry. \
             Install `wmctrl` or use `--region x,y,w,h` / `--fullscreen`."
        );
    }
    let output = Command::new("wmctrl")
        .arg("-lG")
        .output()
        .context("failed to execute `wmctrl -lG`")?;
    if !output.status.success() {
        bail!("`wmctrl -lG` failed; use `--region x,y,w,h` or `--fullscreen`");
    }

    let needle = window_substr.to_ascii_lowercase();
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 8 {
            continue;
        }
        let title = cols[7..].join(" ");
        if title.to_ascii_lowercase().contains(&needle) {
            if let (Ok(x), Ok(y), Ok(width), Ok(height)) = (
                cols[2].parse::<i32>(),
                cols[3].parse::<i32>(),
                cols[4].parse::<u32>(),
                cols[5].parse::<u32>(),
            ) {
                if width > 0 && height > 0 {
                    return Ok((
                        CaptureRegion {
                            x,
                            y,
                            width,
                            height,
                        },
                        title,
                    ));
                }
            }
        }
    }

    bail!("no visible Linux window matching `{}` found", window_substr)
}

#[cfg(target_os = "linux")]
pub fn record_session(
    target: &CaptureTarget,
    duration_secs: f32,
    fps: u32,
    _record_typing: bool,
    out_dir: &Path,
) -> Result<usize> {
    use std::fs;
    use std::process::Command;
    use std::thread;
    use std::time::{Duration, Instant};

    use crate::telemetry::{SessionData, SessionMeta};

    if !duration_secs.is_finite() || duration_secs <= 0.0 {
        bail!("--duration must be a positive finite number");
    }
    if fps == 0 {
        bail!("--fps must be >= 1");
    }

    let tool = detect_linux_capture_tool()?;
    let (region_opt, title) = match target {
        CaptureTarget::Fullscreen => (None, "linux-fullscreen".to_string()),
        CaptureTarget::Region(r) => (Some(*r), format!("region_{}x{}", r.width, r.height)),
        CaptureTarget::Window(substr) => {
            let (r, matched) = resolve_linux_window_region(substr)?;
            (Some(r), matched)
        }
    };

    let frames_dir = out_dir.join("frames");
    fs::create_dir_all(&frames_dir)?;
    clean_stale_frames(&frames_dir)?;

    let fps = fps.clamp(1, 30);
    let total_frames = ((duration_secs.max(0.5) * fps as f32).round() as usize).max(2);
    let frame_period = Duration::from_secs_f64(1.0 / (fps as f64));
    let started = Instant::now();

    let mut frame_times_ms: Vec<u64> = Vec::with_capacity(total_frames);
    let mut rec_w = 0u32;
    let mut rec_h = 0u32;

    for idx in 0..total_frames {
        let tick_start = Instant::now();
        let elapsed_ms = started.elapsed().as_millis() as u64;
        let frame_path = frames_dir.join(format!("frame_{:06}.png", idx));

        let status = match (tool, region_opt) {
            (LinuxCaptureTool::Grim, None) => Command::new("grim").arg(&frame_path).status(),
            (LinuxCaptureTool::Grim, Some(r)) => Command::new("grim")
                .args(["-g", &format!("{},{} {}x{}", r.x, r.y, r.width, r.height)])
                .arg(&frame_path)
                .status(),
            (LinuxCaptureTool::Scrot, None) => {
                Command::new("scrot").arg("-o").arg(&frame_path).status()
            }
            (LinuxCaptureTool::Scrot, Some(r)) => Command::new("scrot")
                .args([
                    "-o",
                    "-a",
                    &format!("{},{},{},{}", r.x, r.y, r.width, r.height),
                ])
                .arg(&frame_path)
                .status(),
            (LinuxCaptureTool::ImageMagickImport, None) => Command::new("import")
                .args(["-window", "root"])
                .arg(&frame_path)
                .status(),
            (LinuxCaptureTool::ImageMagickImport, Some(r)) => Command::new("import")
                .args([
                    "-window",
                    "root",
                    "-crop",
                    &format!("{}x{}+{}+{}", r.width, r.height, r.x, r.y),
                ])
                .arg(&frame_path)
                .status(),
        }
        .context("failed to execute Linux screen capture tool")?;

        if !status.success() {
            bail!(
                "Linux capture command {:?} failed with exit {:?}",
                tool,
                status.code()
            );
        }

        if idx == 0 {
            if let Ok(img) = image::open(&frame_path) {
                rec_w = img.width();
                rec_h = img.height();
            }
        }
        frame_times_ms.push(elapsed_ms);

        if idx + 1 < total_frames {
            if let Some(rem) = frame_period.checked_sub(tick_start.elapsed()) {
                thread::sleep(rem);
            }
        }
    }

    let session = SessionData {
        meta: SessionMeta {
            fps,
            width: rec_w.max(1),
            height: rec_h.max(1),
            window_title: title,
        },
        frame_times_ms,
        events: Vec::new(),
    };
    session.save(out_dir)?;
    Ok(total_frames)
}

// ============================================================================
// Unsupported OS Fallback
// ============================================================================

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
pub fn list_visible_windows() -> Result<Vec<WindowInfo>> {
    Ok(Vec::new())
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
pub fn record_session(
    _target: &CaptureTarget,
    _duration_secs: f32,
    _fps: u32,
    _record_typing: bool,
    _out_dir: &Path,
) -> Result<usize> {
    bail!(
        "native live capture is supported on Windows, macOS, and Linux; \
         pass any directory of `frames/*.png` + `events.json` to `readmeclip render`"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_region_accepts_valid_and_rejects_malformed() {
        let r = parse_region("100, 200, 1280, 720").unwrap();
        assert_eq!(
            r,
            CaptureRegion {
                x: 100,
                y: 200,
                width: 1280,
                height: 720
            }
        );
        // Negative origin allowed for multi-monitor setups
        let neg = parse_region("-1920,0,1920,1080").unwrap();
        assert_eq!(neg.x, -1920);

        assert!(parse_region("100,200,0,720").is_err());
        assert!(parse_region("100,200,1280,0").is_err());
        assert!(parse_region("100,200,1280").is_err());
        assert!(parse_region("100,200,99999,720").is_err());
        assert!(parse_region("abc,0,640,480").is_err());
    }

    #[test]
    fn resolve_capture_target_enforces_exactly_one_mode() {
        assert_eq!(
            resolve_capture_target(Some("Terminal".into()), None, false).unwrap(),
            CaptureTarget::Window("Terminal".into())
        );
        assert_eq!(
            resolve_capture_target(None, Some("0,0,800,600".into()), false).unwrap(),
            CaptureTarget::Region(CaptureRegion {
                x: 0,
                y: 0,
                width: 800,
                height: 600
            })
        );
        assert_eq!(
            resolve_capture_target(None, None, true).unwrap(),
            CaptureTarget::Fullscreen
        );
        assert!(resolve_capture_target(None, None, false).is_err());
        assert!(resolve_capture_target(Some("Code".into()), None, true).is_err());
        assert!(
            resolve_capture_target(Some("Code".into()), Some("0,0,100,100".into()), false).is_err()
        );
        assert!(resolve_capture_target(Some("   ".into()), None, false).is_err());
    }
}
