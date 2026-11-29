use chrono::{DateTime, Local, TimeZone};
use starship_battery::{Manager, State};
use sysinfo::System;

#[derive(Clone, Debug, PartialEq)]
pub struct DeviceSnapshot {
    pub uptime_seconds: u64,
    pub last_boot_display: String,
    pub has_battery: bool,
    pub battery_percent: f32,
    pub battery_health_percent: Option<f32>,
    pub battery_time_remaining: String,
}

impl DeviceSnapshot {
    #[allow(dead_code)]
    pub fn placeholder() -> Self {
        Self {
            uptime_seconds: 0,
            last_boot_display: "Unknown".to_string(),
            has_battery: false,
            battery_percent: 0.0,
            battery_health_percent: None,
            battery_time_remaining: String::new(),
        }
    }
}

/// Formats uptime seconds into `2d 4h 12m`, `4h 03m`, or `12m`.
pub fn format_uptime(seconds: u64) -> String {
    let days = seconds / 86_400;
    let hours = (seconds % 86_400) / 3600;
    let mins = (seconds % 3600) / 60;

    if days > 0 {
        format!("{days}d {hours}h {mins:02}m")
    } else if hours > 0 {
        format!("{hours}h {mins:02}m")
    } else {
        format!("{mins}m")
    }
}

/// Formats a Unix epoch timestamp in local time (`YYYY-MM-DD HH:MM`).
pub fn format_boot_time(boot_timestamp_secs: u64) -> String {
    let Some(utc) = DateTime::from_timestamp(boot_timestamp_secs as i64, 0) else {
        return "Unknown".to_string();
    };
    let local = Local.from_utc_datetime(&utc.naive_utc());
    local.format("%Y-%m-%d %H:%M").to_string()
}

pub fn format_battery_detail(
    health_percent: Option<f32>,
    state_label: &str,
    time_remaining_secs: Option<u64>,
) -> String {
    let mut parts = Vec::new();
    if let Some(h) = health_percent {
        parts.push(format!("Health {:.0}%", h.clamp(0.0, 100.0)));
    }
    if let Some(secs) = time_remaining_secs {
        let hrs = secs / 3600;
        let mins = (secs % 3600) / 60;
        if hrs > 0 {
            parts.push(format!("{hrs}h {mins:02}m {state_label}"));
        } else {
            parts.push(format!("{mins}m {state_label}"));
        }
    } else if !state_label.is_empty() {
        parts.push(state_label.to_string());
    }
    parts.join("  |  ")
}

pub struct DeviceCollector {
    battery_manager: Option<Manager>,
}

impl DeviceCollector {
    pub fn new() -> Self {
        Self {
            battery_manager: Manager::new().ok(),
        }
    }

    pub fn collect(&mut self) -> DeviceSnapshot {
        let uptime_seconds = System::uptime();
        let boot_ts = System::boot_time();
        let last_boot_display = format_boot_time(boot_ts);

        let mut has_battery = false;
        let mut battery_percent = 0.0f32;
        let mut battery_health_percent = None;
        let mut battery_time_remaining = String::new();

        if let Some(mgr) = &self.battery_manager {
            if let Ok(mut batteries) = mgr.batteries() {
                if let Some(Ok(bat)) = batteries.next() {
                    has_battery = true;
                    battery_percent = (bat.state_of_charge().value * 100.0).clamp(0.0, 100.0);
                    let health = (bat.state_of_health().value * 100.0).clamp(0.0, 100.0);
                    if health > 0.0 {
                        battery_health_percent = Some(health);
                    }

                    let (state_label, eta_secs) = match bat.state() {
                        State::Charging => (
                            "to full",
                            bat.time_to_full().map(|t| t.value.max(0.0) as u64),
                        ),
                        State::Discharging => (
                            "left",
                            bat.time_to_empty().map(|t| t.value.max(0.0) as u64),
                        ),
                        State::Full => ("Full", None),
                        _ => ("", None),
                    };

                    battery_time_remaining =
                        format_battery_detail(battery_health_percent, state_label, eta_secs);
                }
            }
        }

        DeviceSnapshot {
            uptime_seconds,
            last_boot_display,
            has_battery,
            battery_percent,
            battery_health_percent,
            battery_time_remaining,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_uptime_handles_days_hours_minutes() {
        assert_eq!(format_uptime(300), "5m");
        assert_eq!(format_uptime(14_580), "4h 03m");
        assert_eq!(format_uptime(2 * 86_400 + 3 * 3600 + 7 * 60), "2d 3h 07m");
    }

    #[test]
    fn format_battery_detail_formats_health_and_eta() {
        assert_eq!(
            format_battery_detail(Some(94.2), "left", Some(5400)),
            "Health 94%  |  1h 30m left"
        );
        assert_eq!(format_battery_detail(Some(100.0), "Full", None), "Health 100%  |  Full");
    }
}
