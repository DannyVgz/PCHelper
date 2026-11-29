use std::ffi::c_void;
use std::net::{IpAddr, ToSocketAddrs};
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags};
use windows::core::{Interface, PCWSTR, PWSTR};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus,
};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, MAX_PATH, RECT, WPARAM};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, IDXGIAdapter3, IDXGIFactory4, DXGI_ADAPTER_FLAG_SOFTWARE,
    DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_QUERY_VIDEO_MEMORY_INFO,
};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC,
    GetDIBits, ReleaseDC, SelectObject, SetStretchBltMode, StretchBlt, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HALFTONE, SRCCOPY,
};
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows::Win32::NetworkManagement::IpHelper::{
    IcmpCloseHandle, IcmpCreateFile, IcmpSendEcho, ICMP_ECHO_REPLY,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, REG_SZ, REG_VALUE_TYPE,
};
use windows::Win32::System::StationsAndDesktops::{
    CloseDesktop, GetUserObjectInformationW, OpenInputDesktop, DESKTOP_ACCESS_FLAGS,
    DESKTOP_CONTROL_FLAGS, UOI_NAME,
};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, EnumWindows, GetForegroundWindow, GetWindow, GetWindowLongW,
    GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
    PostMessageW, SetForegroundWindow, ShowWindow, GWL_EXSTYLE, GW_OWNER, SW_RESTORE, SW_SHOW,
    WM_CLOSE, WS_EX_TOOLWINDOW,
};

/// Best-effort local VRAM usage summary via DXGI (skips software adapters).
pub fn gpu_summary() -> Option<String> {
    unsafe {
        let factory: IDXGIFactory4 = CreateDXGIFactory1().ok()?;
        let mut best: Option<(u64, u64)> = None;
        let mut idx = 0u32;

        while let Ok(adapter) = factory.EnumAdapters1(idx) {
            idx += 1;
            let Ok(desc) = adapter.GetDesc1() else {
                continue;
            };
            if (desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0 {
                continue;
            }
            let Ok(adapter3) = adapter.cast::<IDXGIAdapter3>() else {
                continue;
            };
            let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
            if adapter3
                .QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut info)
                .is_ok()
                && info.Budget > 0
            {
                let replace = match best {
                    None => true,
                    Some((_, best_budget)) => info.Budget > best_budget,
                };
                if replace {
                    best = Some((info.CurrentUsage, info.Budget));
                }
            }
        }

        best.map(|(used, budget)| {
            let gb = 1024.0 * 1024.0 * 1024.0;
            format!(
                "VRAM {:.1}/{:.1} GB",
                used as f64 / gb,
                budget as f64 / gb
            )
        })
    }
}

/// Detects the foreground window's executable stem (e.g. `Code.exe` -> `Code`).
pub fn active_app_name() -> Option<String> {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_invalid() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return None;
        }

        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; MAX_PATH as usize];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_FORMAT(0),
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(handle);

        if !ok || len == 0 {
            return None;
        }

        let full_path = String::from_utf16_lossy(&buf[..len as usize]);
        let stem = Path::new(&full_path)
            .file_stem()
            .and_then(|s| s.to_str())?
            .trim()
            .to_string();

        if stem.is_empty()
            || stem.eq_ignore_ascii_case("LockApp")
            || stem.eq_ignore_ascii_case("ShellExperienceHost")
        {
            return None;
        }

        Some(stem)
    }
}

/// Returns seconds since last mouse or keyboard input via `GetLastInputInfo`.
pub fn idle_seconds() -> u64 {
    unsafe {
        let mut lii = LASTINPUTINFO {
            cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        if GetLastInputInfo(&mut lii).as_bool() {
            let now = GetTickCount();
            (now.wrapping_sub(lii.dwTime) / 1000) as u64
        } else {
            0
        }
    }
}

/// Returns `true` when the input desktop is locked or on a secure desktop.
pub fn is_screen_locked() -> bool {
    unsafe {
        let Ok(hdesk) = OpenInputDesktop(
            DESKTOP_CONTROL_FLAGS(0),
            false,
            DESKTOP_ACCESS_FLAGS(0x0001),
        ) else {
            return true;
        };
        let mut name_buf = [0u16; 128];
        let mut needed = 0u32;
        let ok = GetUserObjectInformationW(
            HANDLE(hdesk.0),
            UOI_NAME,
            Some(name_buf.as_mut_ptr() as *mut c_void),
            (name_buf.len() * 2) as u32,
            Some(&mut needed),
        )
        .is_ok();
        let _ = CloseDesktop(hdesk);

        if !ok {
            return true;
        }
        let u16_len = (needed as usize / 2).saturating_sub(1).min(name_buf.len());
        let name = String::from_utf16_lossy(&name_buf[..u16_len]);
        !name.eq_ignore_ascii_case("Default")
    }
}

/// Unprivileged IPv4 ICMP echo ping using `IcmpSendEcho` (1000ms timeout).
pub fn ping_host_ms(host: &str) -> Option<u32> {
    let trimmed = host.trim();
    if trimmed.is_empty() {
        return None;
    }

    let ipv4 = if let Ok(IpAddr::V4(v4)) = trimmed.parse::<IpAddr>() {
        v4
    } else {
        (trimmed, 0u16)
            .to_socket_addrs()
            .ok()?
            .find_map(|sa| match sa.ip() {
                IpAddr::V4(v4) => Some(v4),
                IpAddr::V6(_) => None,
            })?
    };

    // Windows IcmpSendEcho expects IPv4 address in network byte order inside u32.
    let dest_addr = u32::from_ne_bytes(ipv4.octets());
    let payload = [0x50u8; 32];
    let mut reply_buf = [0u8; std::mem::size_of::<ICMP_ECHO_REPLY>() + 64];

    unsafe {
        let handle = IcmpCreateFile().ok()?;
        let count = IcmpSendEcho(
            handle,
            dest_addr,
            payload.as_ptr() as *const c_void,
            payload.len() as u16,
            None,
            reply_buf.as_mut_ptr() as *mut c_void,
            reply_buf.len() as u32,
            1000,
        );
        let _ = IcmpCloseHandle(handle);

        if count == 0 {
            return None;
        }

        let reply = &*(reply_buf.as_ptr() as *const ICMP_ECHO_REPLY);
        if reply.Status == 0 {
            Some(reply.RoundTripTime)
        } else {
            None
        }
    }
}

/// Registers or removes `PCHelper` in `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
pub fn set_autostart(enabled: bool) -> Result<(), String> {
    let subkey: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Run\0"
        .encode_utf16()
        .collect();
    let value_name: Vec<u16> = "PCHelper\0".encode_utf16().collect();

    unsafe {
        let mut hkey = HKEY::default();
        let status = RegCreateKeyW(HKEY_CURRENT_USER, PCWSTR(subkey.as_ptr()), &mut hkey);
        if status.is_err() {
            return Err(format!("RegCreateKeyW failed: {:?}", status));
        }

        let res = if enabled {
            let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
            let exe_quoted = format!("\"{}\"\0", exe.display());
            let utf16: Vec<u16> = exe_quoted.encode_utf16().collect();
            let bytes = std::slice::from_raw_parts(utf16.as_ptr() as *const u8, utf16.len() * 2);
            let s = RegSetValueExW(
                hkey,
                PCWSTR(value_name.as_ptr()),
                Some(0),
                REG_SZ,
                Some(bytes),
            );
            if s.is_err() {
                Err(format!("RegSetValueExW failed: {:?}", s))
            } else {
                Ok(())
            }
        } else {
            let s = RegDeleteValueW(hkey, PCWSTR(value_name.as_ptr()));
            // Ignore ERROR_FILE_NOT_FOUND when already absent
            if s.is_err() && s.0 != 2 {
                Err(format!("RegDeleteValueW failed: {:?}", s))
            } else {
                Ok(())
            }
        };

        let _ = RegCloseKey(hkey);
        res
    }
}

fn read_hklm_string(subkey_str: &str, value_str: &str) -> Option<String> {
    let subkey: Vec<u16> = subkey_str.encode_utf16().chain(Some(0)).collect();
    let value: Vec<u16> = value_str.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(subkey.as_ptr()),
            Some(0),
            KEY_READ,
            &mut hkey,
        )
        .is_err()
        {
            return None;
        }
        let mut kind = REG_VALUE_TYPE::default();
        let mut buf = [0u16; 256];
        let mut byte_len = (buf.len() * 2) as u32;
        let ok = RegQueryValueExW(
            hkey,
            PCWSTR(value.as_ptr()),
            None,
            Some(&mut kind),
            Some(buf.as_mut_ptr() as *mut u8),
            Some(&mut byte_len),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);
        if !ok || kind != REG_SZ || byte_len < 2 {
            return None;
        }
        let u16_len = (byte_len as usize / 2).saturating_sub(1).min(buf.len());
        let s = String::from_utf16_lossy(&buf[..u16_len]).trim().to_string();
        if s.is_empty() {
            None
        } else {
            Some(s)
        }
    }
}

/// Reads system manufacturer and product/laptop model from Windows BIOS registry keys.
pub fn hardware_model() -> Option<String> {
    let bios_key = "HARDWARE\\DESCRIPTION\\System\\BIOS";
    let mfg = read_hklm_string(bios_key, "SystemManufacturer");
    let prod = read_hklm_string(bios_key, "SystemProductName");
    match (mfg, prod) {
        (Some(m), Some(p)) if !p.eq_ignore_ascii_case("System Product Name") => {
            if p.to_ascii_lowercase().starts_with(&m.to_ascii_lowercase()) {
                Some(p)
            } else {
                Some(format!("{m} {p}"))
            }
        }
        (Some(m), _) => Some(m),
        (_, Some(p)) => Some(p),
        _ => None,
    }
}

/// Returns the primary hardware GPU adapter name and dedicated VRAM via DXGI.
pub fn gpu_adapter_info() -> Option<String> {
    unsafe {
        let factory: IDXGIFactory4 = CreateDXGIFactory1().ok()?;
        let mut best: Option<(String, u64)> = None;
        let mut idx = 0u32;

        while let Ok(adapter) = factory.EnumAdapters1(idx) {
            idx += 1;
            let Ok(desc) = adapter.GetDesc1() else {
                continue;
            };
            if (desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0 {
                continue;
            }
            let end = desc
                .Description
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(desc.Description.len());
            let name = String::from_utf16_lossy(&desc.Description[..end])
                .trim()
                .to_string();
            let vram = desc.DedicatedVideoMemory as u64;
            let replace = match &best {
                None => true,
                Some((_, best_vram)) => vram > *best_vram,
            };
            if replace && !name.is_empty() {
                best = Some((name, vram));
            }
        }

        best.map(|(name, vram)| {
            if vram > 0 {
                let gb = vram as f64 / (1024.0 * 1024.0 * 1024.0);
                format!("{name} ({gb:.1} GB)")
            } else {
                name
            }
        })
    }
}

/// Reads active Windows toast notifications from `%LOCALAPPDATA%\Microsoft\Windows\Notifications\wpndatabase.db`.
pub fn read_notifications() -> crate::monitor::notifications::NotificationsSnapshot {
    use crate::monitor::notifications::{
        format_handler_name, parse_toast_xml, NotificationItem, NotificationsSnapshot,
    };

    let Some(local_app_data) = std::env::var_os("LOCALAPPDATA") else {
        return NotificationsSnapshot::empty(Some("LOCALAPPDATA not available".to_string()));
    };
    let db_path = PathBuf::from(local_app_data)
        .join("Microsoft")
        .join("Windows")
        .join("Notifications")
        .join("wpndatabase.db");

    if !db_path.exists() {
        return NotificationsSnapshot::empty(Some("No notification database found".to_string()));
    }

    let Ok(conn) = Connection::open_with_flags(
        &db_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    ) else {
        return NotificationsSnapshot::empty(Some("Notification DB locked".to_string()));
    };

    let count: usize = conn
        .query_row(
            "SELECT COUNT(*) FROM Notification WHERE Type = 'toast'",
            [],
            |row| row.get::<_, i64>(0),
        )
        .map(|c| c.max(0) as usize)
        .unwrap_or(0);

    let mut items = Vec::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT COALESCE(h.PrimaryId, ''), COALESCE(CAST(n.Payload AS TEXT), '')
         FROM Notification n
         LEFT JOIN NotificationHandler h ON n.HandlerId = h.RecordId
         WHERE n.Type = 'toast'
         ORDER BY n.ArrivalTime DESC
         LIMIT 10",
    ) {
        if let Ok(rows) = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        }) {
            for (primary_id, payload) in rows.flatten() {
                let app_name = format_handler_name(&primary_id);
                let (title, body) = parse_toast_xml(&payload);
                if !title.is_empty() || !body.is_empty() {
                    items.push(NotificationItem {
                        app_name,
                        title,
                        body,
                    });
                }
            }
        }
    }

    NotificationsSnapshot {
        count,
        items,
        status_note: None,
    }
}

/// Enumerates active Windows SMTC media sessions (Spotify, browsers, VLC, etc.).
pub fn list_media_sessions() -> Vec<crate::monitor::music::MediaSessionInfo> {
    use crate::monitor::music::{friendly_source_name, MediaSessionInfo};

    let Ok(op) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync() else {
        return Vec::new();
    };
    let Ok(manager) = op.join() else {
        return Vec::new();
    };
    let Ok(sessions) = manager.GetSessions() else {
        return Vec::new();
    };

    let mut out = Vec::new();
    let count = sessions.Size().unwrap_or(0);
    for i in 0..count {
        let Ok(session) = sessions.GetAt(i) else {
            continue;
        };
        let source_id = session
            .SourceAppUserModelId()
            .map(|h| h.to_string())
            .unwrap_or_default();
        let source_label = friendly_source_name(&source_id);

        let is_playing = session
            .GetPlaybackInfo()
            .and_then(|info| info.PlaybackStatus())
            .map(|s| s == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing)
            .unwrap_or(false);

        let (title, artist) = session
            .TryGetMediaPropertiesAsync()
            .ok()
            .and_then(|p| p.join().ok())
            .map(|props| {
                let t = props.Title().map(|h| h.to_string()).unwrap_or_default();
                let a = props.Artist().map(|h| h.to_string()).unwrap_or_default();
                (t, a)
            })
            .unwrap_or_default();

        out.push(MediaSessionInfo {
            source_id,
            source_label,
            title,
            artist,
            is_playing,
        });
    }
    out
}

/// Sends PlayPause, Next, or Previous to the preferred Windows SMTC media session.
pub fn media_control_action(
    preferred_source: &str,
    action: crate::monitor::music::MediaAction,
) {
    use crate::monitor::music::{friendly_source_name, MediaAction};

    let Ok(op) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync() else {
        return;
    };
    let Ok(manager) = op.join() else {
        return;
    };
    let Ok(sessions) = manager.GetSessions() else {
        return;
    };

    let count = sessions.Size().unwrap_or(0);
    let mut target = None;
    let mut fallback = None;

    for i in 0..count {
        let Ok(session) = sessions.GetAt(i) else {
            continue;
        };
        let source_id = session
            .SourceAppUserModelId()
            .map(|h| h.to_string())
            .unwrap_or_default();
        let label = friendly_source_name(&source_id);
        if preferred_source != "Auto" && label.eq_ignore_ascii_case(preferred_source) {
            target = Some(session);
            break;
        }
        if fallback.is_none() {
            fallback = Some(session);
        }
    }

    if let Some(session) = target.or(fallback) {
        match action {
            MediaAction::PlayPause => {
                if let Ok(op) = session.TryTogglePlayPauseAsync() {
                    let _ = op.join();
                }
            }
            MediaAction::Next => {
                if let Ok(op) = session.TrySkipNextAsync() {
                    let _ = op.join();
                }
            }
            MediaAction::Previous => {
                if let Ok(op) = session.TrySkipPreviousAsync() {
                    let _ = op.join();
                }
            }
        }
    }
}

/// Enumerates visible top-level desktop application windows (taskbar-style filter).
pub fn list_open_windows() -> Vec<crate::monitor::open_apps::OpenAppWindow> {
    use crate::monitor::open_apps::OpenAppWindow;

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> windows::core::BOOL {
        if !IsWindowVisible(hwnd).as_bool() {
            return true.into();
        }
        // Skip owned/popup windows and tool windows
        if let Ok(owner) = GetWindow(hwnd, GW_OWNER) {
            if !owner.is_invalid() {
                return true.into();
            }
        }
        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE);
        if (ex_style & WS_EX_TOOLWINDOW.0 as i32) != 0 {
            return true.into();
        }

        let mut title_buf = [0u16; 256];
        let title_len = GetWindowTextW(hwnd, &mut title_buf);
        if title_len <= 0 {
            return true.into();
        }
        let title = String::from_utf16_lossy(&title_buf[..title_len as usize])
            .trim()
            .to_string();
        if title.is_empty() || title == "Program Manager" || title == "PCHelper" {
            return true.into();
        }

        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return true.into();
        }

        let mut app_name = String::new();
        if let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            let mut path_buf = [0u16; MAX_PATH as usize];
            let mut len = path_buf.len() as u32;
            if QueryFullProcessImageNameW(
                handle,
                PROCESS_NAME_FORMAT(0),
                PWSTR(path_buf.as_mut_ptr()),
                &mut len,
            )
            .is_ok()
                && len > 0
            {
                let full = String::from_utf16_lossy(&path_buf[..len as usize]);
                if let Some(stem) = Path::new(&full).file_stem().and_then(|s| s.to_str()) {
                    app_name = stem.trim().to_string();
                }
            }
            let _ = CloseHandle(handle);
        }

        if app_name.is_empty()
            || app_name.eq_ignore_ascii_case("ApplicationFrameHost")
            || app_name.eq_ignore_ascii_case("TextInputHost")
        {
            return true.into();
        }

        let list = &mut *(lparam.0 as *mut Vec<OpenAppWindow>);
        let preview_rgba = if list.len() < 12 && !IsIconic(hwnd).as_bool() {
            capture_window_thumbnail(hwnd, 96, 54)
        } else {
            None
        };
        list.push(OpenAppWindow {
            id: hwnd.0 as usize as u64,
            app_name,
            title,
            preview_rgba,
        });
        true.into()
    }

    let mut windows_list: Vec<OpenAppWindow> = Vec::new();
    unsafe {
        let ptr = &mut windows_list as *mut Vec<OpenAppWindow> as isize;
        let _ = EnumWindows(Some(enum_proc), LPARAM(ptr));
    }
    windows_list
}

/// Captures a downscaled RGBA thumbnail `(thumb_w, thumb_h, bytes)` of `hwnd`.
unsafe fn capture_window_thumbnail(
    hwnd: HWND,
    thumb_w: i32,
    thumb_h: i32,
) -> Option<(u32, u32, Vec<u8>)> {
    let mut rect = RECT::default();
    if GetWindowRect(hwnd, &mut rect).is_err() {
        return None;
    }
    let src_w = rect.right - rect.left;
    let src_h = rect.bottom - rect.top;
    if src_w <= 10 || src_h <= 10 {
        return None;
    }

    let screen_dc = GetDC(None);
    if screen_dc.is_invalid() {
        return None;
    }
    let src_dc = CreateCompatibleDC(Some(screen_dc));
    let dst_dc = CreateCompatibleDC(Some(screen_dc));
    if src_dc.is_invalid() || dst_dc.is_invalid() {
        if !src_dc.is_invalid() {
            let _ = DeleteDC(src_dc);
        }
        if !dst_dc.is_invalid() {
            let _ = DeleteDC(dst_dc);
        }
        let _ = ReleaseDC(None, screen_dc);
        return None;
    }

    let src_bmp = CreateCompatibleBitmap(screen_dc, src_w, src_h);
    let dst_bmp = CreateCompatibleBitmap(screen_dc, thumb_w, thumb_h);
    if src_bmp.is_invalid() || dst_bmp.is_invalid() {
        if !src_bmp.is_invalid() {
            let _ = DeleteObject(src_bmp.into());
        }
        if !dst_bmp.is_invalid() {
            let _ = DeleteObject(dst_bmp.into());
        }
        let _ = DeleteDC(src_dc);
        let _ = DeleteDC(dst_dc);
        let _ = ReleaseDC(None, screen_dc);
        return None;
    }

    let old_src = SelectObject(src_dc, src_bmp.into());
    let old_dst = SelectObject(dst_dc, dst_bmp.into());

    // PW_RENDERFULLCONTENT = 2 captures DWM/DirectComposition windows accurately
    let printed = PrintWindow(hwnd, src_dc, PRINT_WINDOW_FLAGS(2)).as_bool();
    if !printed {
        let _ = BitBlt(src_dc, 0, 0, src_w, src_h, Some(screen_dc), rect.left, rect.top, SRCCOPY);
    }

    let _ = SetStretchBltMode(dst_dc, HALFTONE);
    let _ = StretchBlt(dst_dc, 0, 0, thumb_w, thumb_h, Some(src_dc), 0, 0, src_w, src_h, SRCCOPY);

    let mut bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: thumb_w,
            biHeight: -thumb_h, // top-down
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };

    let mut pixels = vec![0u8; (thumb_w * thumb_h * 4) as usize];
    let lines = GetDIBits(
        dst_dc,
        dst_bmp,
        0,
        thumb_h as u32,
        Some(pixels.as_mut_ptr() as *mut c_void),
        &mut bmi,
        DIB_RGB_COLORS,
    );

    SelectObject(src_dc, old_src);
    SelectObject(dst_dc, old_dst);
    let _ = DeleteObject(src_bmp.into());
    let _ = DeleteObject(dst_bmp.into());
    let _ = DeleteDC(src_dc);
    let _ = DeleteDC(dst_dc);
    let _ = ReleaseDC(None, screen_dc);

    if lines == 0 {
        return None;
    }

    // Convert BGRA -> RGBA with opaque alpha
    for chunk in pixels.chunks_exact_mut(4) {
        chunk.swap(0, 2);
        chunk[3] = 255;
    }

    Some((thumb_w as u32, thumb_h as u32, pixels))
}

/// Restores (if minimized) and brings the given `HWND` to the foreground.
pub fn focus_open_window(id: u64) {
    let hwnd = HWND(id as usize as *mut c_void);
    if hwnd.is_invalid() {
        return;
    }
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        } else {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
    }
}

/// Opens Windows File Explorer directly to `path` (or selects the file).
pub fn open_in_file_explorer(path: &str, is_dir: bool) {
    let mut cmd = std::process::Command::new("explorer.exe");
    if is_dir {
        cmd.arg(path);
    } else {
        cmd.arg(format!("/select,{path}"));
    }
    let _ = cmd.spawn();
}

/// Sends `WM_CLOSE` to an open application window so it closes cleanly.
pub fn close_open_window(id: u64) {
    let hwnd = HWND(id as usize as *mut c_void);
    if hwnd.is_invalid() {
        return;
    }
    unsafe {
        let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
}

/// Attempts to clear active toast notifications from `wpndatabase.db`.
pub fn clear_notifications() -> Result<(), String> {
    let Some(local_app_data) = std::env::var_os("LOCALAPPDATA") else {
        return Err("LOCALAPPDATA not available".to_string());
    };
    let db_path = PathBuf::from(local_app_data)
        .join("Microsoft")
        .join("Windows")
        .join("Notifications")
        .join("wpndatabase.db");
    if !db_path.exists() {
        return Ok(());
    }
    let conn = Connection::open_with_flags(
        &db_path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|_| "Locked by Windows Notification service".to_string())?;
    conn.execute("DELETE FROM Notification WHERE Type = 'toast'", [])
        .map_err(|_| "Locked by Windows Notification service".to_string())?;
    Ok(())
}
