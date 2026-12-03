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

    unsafe {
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
pub fn list_visible_windows() -> Result<Vec<WindowInfo>> {
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, RECT};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowRect, GetWindowTextLengthW, GetWindowTextW, IsWindowVisible,
    };

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        if IsWindowVisible(hwnd) == 0 {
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
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        if GetWindowRect(hwnd, &mut rect) == 0 {
            return 1;
        }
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

#[cfg(windows)]
pub fn record_window_session(
    window_substr: &str,
    duration_secs: f32,
    fps: u32,
    out_dir: &Path,
) -> Result<usize> {
    use std::fs;
    use std::thread;
    use std::time::{Duration, Instant};

    use anyhow::{anyhow, bail};
    use image::RgbaImage;
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, POINT, RECT};
    use windows_sys::Win32::Graphics::Gdi::{
        CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetWindowDC,
        ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HDC,
    };
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetCursorPos, GetWindowRect, GetWindowTextLengthW, GetWindowTextW,
        IsWindowVisible,
    };

    #[link(name = "user32")]
    extern "system" {
        fn PrintWindow(hwnd: HWND, hdc: HDC, nflags: u32) -> BOOL;
    }

    use crate::telemetry::{EventKind, InputEvent, SessionData, SessionMeta};

    struct FindCtx {
        needle: String,
        found: Option<(HWND, String)>,
    }

    unsafe extern "system" fn find_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        if IsWindowVisible(hwnd) == 0 {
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

    let fps = fps.clamp(2, 30);
    let total_frames = ((duration_secs.max(0.5) * fps as f32).round() as usize).max(2);
    let frame_period = Duration::from_secs_f64(1.0 / (fps as f64));
    let mut events: Vec<InputEvent> = Vec::new();
    let mut prev_down = false;
    let mut rec_w = 0u32;
    let mut rec_h = 0u32;
    let started = Instant::now();

    for idx in 0..total_frames {
        let tick_start = Instant::now();
        let elapsed_ms = started.elapsed().as_millis() as u64;

        let mut rect = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        unsafe {
            if GetWindowRect(hwnd, &mut rect) == 0 {
                bail!("window closed during recording");
            }
        }
        let w = (rect.right - rect.left).max(1) as u32;
        let h = (rect.bottom - rect.top).max(1) as u32;
        rec_w = w;
        rec_h = h;

        let img = unsafe {
            let hwnd_dc = GetWindowDC(hwnd);
            let mem_dc = CreateCompatibleDC(hwnd_dc);
            let bmp = CreateCompatibleBitmap(hwnd_dc, w as i32, h as i32);
            let old = SelectObject(mem_dc, bmp);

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
            GetDIBits(
                mem_dc,
                bmp,
                0,
                h,
                bgra.as_mut_ptr() as *mut _,
                &mut bmi,
                DIB_RGB_COLORS,
            );

            SelectObject(mem_dc, old);
            DeleteObject(bmp);
            DeleteDC(mem_dc);
            ReleaseDC(hwnd, hwnd_dc);

            // Convert BGRA -> RGBA with opaque alpha
            for px in bgra.chunks_exact_mut(4) {
                px.swap(0, 2);
                px[3] = 255;
            }
            RgbaImage::from_raw(w, h, bgra).ok_or_else(|| anyhow!("failed to build frame image"))?
        };

        let frame_path = frames_dir.join(format!("frame_{:04}.png", idx));
        img.save(&frame_path)?;

        // Sample cursor position & click state relative to window
        let mut pt = POINT { x: 0, y: 0 };
        let down = unsafe {
            let _ = GetCursorPos(&mut pt);
            (GetAsyncKeyState(VK_LBUTTON as i32) as u16 & 0x8000) != 0
        };
        if pt.x >= rect.left && pt.x <= rect.right && pt.y >= rect.top && pt.y <= rect.bottom {
            let nx = (pt.x - rect.left) as f32 / (w as f32);
            let ny = (pt.y - rect.top) as f32 / (h as f32);
            if down && !prev_down {
                events.push(InputEvent {
                    time_ms: elapsed_ms,
                    x: nx,
                    y: ny,
                    kind: EventKind::Click,
                    zoom: None,
                    key: None,
                });
            } else {
                events.push(InputEvent {
                    time_ms: elapsed_ms,
                    x: nx,
                    y: ny,
                    kind: EventKind::Move,
                    zoom: None,
                    key: None,
                });
            }
        }
        prev_down = down;

        if let Some(rem) = frame_period.checked_sub(tick_start.elapsed()) {
            thread::sleep(rem);
        }
    }

    let session = SessionData {
        meta: SessionMeta {
            fps,
            width: rec_w,
            height: rec_h,
            window_title: title,
        },
        events,
    };
    session.save(out_dir)?;
    Ok(total_frames)
}

#[cfg(not(windows))]
pub fn record_window_session(
    _window_substr: &str,
    _duration_secs: f32,
    _fps: u32,
    _out_dir: &Path,
) -> Result<usize> {
    anyhow::bail!(
        "native window recording in v0.1 is implemented for Windows (Win32 PrintWindow); \
         on macOS/Linux pass any directory of `frames/*.png` + `events.json` to `readmeclip render`"
    )
}
