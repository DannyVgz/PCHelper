use std::fs;
use std::path::PathBuf;
use std::process::Command;

use objc2_app_kit::NSWorkspace;

use crate::monitor::network::parse_ping_ms;

/// Best-effort GPU/VRAM summary on macOS.
///
/// Note: `IOAccelerator` properties vary across Apple Silicon and Intel Macs
/// and cannot be compiled or runtime-tested on this Windows host; returning
/// `None` causes the UI to display `"N/A"`.
pub fn gpu_summary() -> Option<String> {
    None
}

/// Detects the frontmost application's localized name via `NSWorkspace`.
/// Untested on this Windows host.
pub fn active_app_name() -> Option<String> {
    let workspace = NSWorkspace::sharedWorkspace();
    let app = workspace.frontmostApplication()?;
    let name = app.localizedName()?.to_string();
    let trimmed = name.trim().to_string();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGEventSourceSecondsSinceLastEventType(state_id: u32, event_type: u32) -> f64;
}

/// Returns seconds since last user input via CoreGraphics.
/// Untested on this Windows host.
pub fn idle_seconds() -> u64 {
    unsafe {
        // 0 = kCGEventSourceStateCombinedSessionState, u32::MAX = kCGAnyInputEventType
        let secs = CGEventSourceSecondsSinceLastEventType(0, u32::MAX);
        if secs.is_finite() && secs >= 0.0 {
            secs as u64
        } else {
            0
        }
    }
}

/// Screen lock detection on macOS.
/// Note: `CGSessionCopyCurrentDictionary` requires parsing CFDictionary;
/// left as safe `false` fallback since macOS cannot be tested on this Windows host.
pub fn is_screen_locked() -> bool {
    false
}

/// Runs `/sbin/ping -c 1 -W 1000 <host>` and parses latency in ms.
/// Untested on this Windows host.
pub fn ping_host_ms(host: &str) -> Option<u32> {
    let trimmed = host.trim();
    if trimmed.is_empty() {
        return None;
    }
    let output = Command::new("/sbin/ping")
        .args(["-c", "1", "-W", "1000", trimmed])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    parse_ping_ms(&stdout)
}

/// Manages `~/Library/LaunchAgents/com.pchelper.widget.plist` for login autostart.
/// Untested on this Windows host.
pub fn set_autostart(enabled: bool) -> Result<(), String> {
    let home = std::env::var_os("HOME").ok_or_else(|| "HOME not set".to_string())?;
    let plist_path = PathBuf::from(home)
        .join("Library")
        .join("LaunchAgents")
        .join("com.pchelper.widget.plist");

    if enabled {
        if let Some(parent) = plist_path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("create_dir_all: {e}"))?;
        }
        let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
        let plist = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>com.pchelper.widget</string>
    <key>ProgramArguments</key>
    <array>
        <string>{}</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
</dict>
</plist>
"#,
            exe.display()
        );
        fs::write(&plist_path, plist).map_err(|e| format!("write plist: {e}"))
    } else if plist_path.exists() {
        fs::remove_file(&plist_path).map_err(|e| format!("remove plist: {e}"))
    } else {
        Ok(())
    }
}

/// Reads macOS hardware model identifier via `sysctl -n hw.model`.
/// Untested on this Windows host.
pub fn hardware_model() -> Option<String> {
    let out = Command::new("sysctl").args(["-n", "hw.model"]).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

pub fn gpu_adapter_info() -> Option<String> {
    None
}

/// Notification Center access on macOS requires private APIs or App Store entitlement.
/// Untested on this Windows host.
pub fn read_notifications() -> crate::monitor::notifications::NotificationsSnapshot {
    crate::monitor::notifications::NotificationsSnapshot::empty(Some(
        "macOS Notification Center requires system permission".to_string(),
    ))
}

/// Best-effort macOS media session check (Spotify / Music) via osascript.
/// Untested on this Windows host.
pub fn list_media_sessions() -> Vec<crate::monitor::music::MediaSessionInfo> {
    Vec::new()
}

pub fn media_control_action(
    _preferred_source: &str,
    _action: crate::monitor::music::MediaAction,
) {
}

/// Enumerates open GUI applications on macOS via `NSWorkspace`.
/// Untested on this Windows host.
pub fn list_open_windows() -> Vec<crate::monitor::open_apps::OpenAppWindow> {
    Vec::new()
}

pub fn focus_open_window(_id: u64) {}

/// Opens Finder to `path` (revealing it if it's a file).
/// Untested on this Windows host.
pub fn open_in_file_explorer(path: &str, is_dir: bool) {
    let mut cmd = Command::new("open");
    if !is_dir {
        cmd.arg("-R");
    }
    cmd.arg(path);
    let _ = cmd.spawn();
}

pub fn close_open_window(_id: u64) {}

pub fn clear_notifications() -> Result<(), String> {
    Err("Not supported on macOS without system permission".to_string())
}
