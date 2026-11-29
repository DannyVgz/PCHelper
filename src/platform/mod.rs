#[cfg(target_os = "windows")]
pub mod windows;

#[cfg(target_os = "macos")]
pub mod macos;

/// Best-effort GPU/VRAM summary string (returns `None` when unsupported).
pub fn gpu_summary() -> Option<String> {
    #[cfg(target_os = "windows")]
    {
        windows::gpu_summary()
    }
    #[cfg(target_os = "macos")]
    {
        macos::gpu_summary()
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        None
    }
}

/// Returns the name of the currently active foreground application.
pub fn active_app_name() -> Option<String> {
    #[cfg(target_os = "windows")]
    {
        windows::active_app_name()
    }
    #[cfg(target_os = "macos")]
    {
        macos::active_app_name()
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        None
    }
}

/// Returns seconds since the last user keyboard/mouse input.
pub fn idle_seconds() -> u64 {
    #[cfg(target_os = "windows")]
    {
        windows::idle_seconds()
    }
    #[cfg(target_os = "macos")]
    {
        macos::idle_seconds()
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        0
    }
}

/// Returns `true` if the OS session/screen is currently locked.
pub fn is_screen_locked() -> bool {
    #[cfg(target_os = "windows")]
    {
        windows::is_screen_locked()
    }
    #[cfg(target_os = "macos")]
    {
        macos::is_screen_locked()
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        false
    }
}

/// Measures round-trip ICMP latency in ms to `host` (only called when user enables ping).
pub fn ping_host_ms(host: &str) -> Option<u32> {
    #[cfg(target_os = "windows")]
    {
        windows::ping_host_ms(host)
    }
    #[cfg(target_os = "macos")]
    {
        macos::ping_host_ms(host)
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = host;
        None
    }
}

/// Enables or disables starting PCHelper automatically at OS login.
pub fn set_autostart(enabled: bool) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        windows::set_autostart(enabled)
    }
    #[cfg(target_os = "macos")]
    {
        macos::set_autostart(enabled)
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = enabled;
        Err("Autostart not supported on this platform".to_string())
    }
}

/// Returns the hardware manufacturer + model name (e.g. laptop or motherboard model).
pub fn hardware_model() -> Option<String> {
    #[cfg(target_os = "windows")]
    {
        windows::hardware_model()
    }
    #[cfg(target_os = "macos")]
    {
        macos::hardware_model()
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        None
    }
}

/// Returns the primary hardware GPU adapter name and dedicated VRAM.
pub fn gpu_adapter_info() -> Option<String> {
    #[cfg(target_os = "windows")]
    {
        windows::gpu_adapter_info()
    }
    #[cfg(target_os = "macos")]
    {
        macos::gpu_adapter_info()
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        None
    }
}

/// Reads active system notifications and badge count.
pub fn read_notifications() -> crate::monitor::notifications::NotificationsSnapshot {
    #[cfg(target_os = "windows")]
    {
        windows::read_notifications()
    }
    #[cfg(target_os = "macos")]
    {
        macos::read_notifications()
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        crate::monitor::notifications::NotificationsSnapshot::empty(None)
    }
}

/// Enumerates active OS media playback sessions (Spotify, browsers, media players, etc.).
pub fn list_media_sessions() -> Vec<crate::monitor::music::MediaSessionInfo> {
    #[cfg(target_os = "windows")]
    {
        windows::list_media_sessions()
    }
    #[cfg(target_os = "macos")]
    {
        macos::list_media_sessions()
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        Vec::new()
    }
}

/// Sends a playback control command (`PlayPause`, `Next`, `Previous`) to the selected source.
pub fn media_control_action(
    preferred_source: &str,
    action: crate::monitor::music::MediaAction,
) {
    #[cfg(target_os = "windows")]
    {
        windows::media_control_action(preferred_source, action);
    }
    #[cfg(target_os = "macos")]
    {
        macos::media_control_action(preferred_source, action);
    }
}

/// Lists visible, open desktop application windows on the OS.
pub fn list_open_windows() -> Vec<crate::monitor::open_apps::OpenAppWindow> {
    #[cfg(target_os = "windows")]
    {
        windows::list_open_windows()
    }
    #[cfg(target_os = "macos")]
    {
        macos::list_open_windows()
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        Vec::new()
    }
}

/// Restores and brings the selected OS application window to the foreground.
pub fn focus_open_window(id: u64) {
    #[cfg(target_os = "windows")]
    {
        windows::focus_open_window(id);
    }
    #[cfg(target_os = "macos")]
    {
        macos::focus_open_window(id);
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = id;
    }
}

/// Opens the OS file explorer directly to `path` (selecting it if it's a file).
pub fn open_in_file_explorer(path: &str, is_dir: bool) {
    #[cfg(target_os = "windows")]
    {
        windows::open_in_file_explorer(path, is_dir);
    }
    #[cfg(target_os = "macos")]
    {
        macos::open_in_file_explorer(path, is_dir);
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = (path, is_dir);
    }
}

/// Sends a polite close request (`WM_CLOSE` on Windows) to an open application window.
pub fn close_open_window(id: u64) {
    #[cfg(target_os = "windows")]
    {
        windows::close_open_window(id);
    }
    #[cfg(target_os = "macos")]
    {
        macos::close_open_window(id);
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = id;
    }
}

/// Attempts to clear active OS toast notifications.
pub fn clear_notifications() -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        windows::clear_notifications()
    }
    #[cfg(target_os = "macos")]
    {
        macos::clear_notifications()
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        Err("Not supported on this platform".to_string())
    }
}
