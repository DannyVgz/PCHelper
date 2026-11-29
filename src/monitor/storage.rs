use std::collections::HashSet;
use sysinfo::Disks;

#[derive(Clone, Debug, PartialEq)]
pub struct DriveInfo {
    pub name: String,
    pub used_bytes: u64,
    pub total_bytes: u64,
    pub used_percent: f32,
    pub is_low_space: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StorageSnapshot {
    pub drives: Vec<DriveInfo>,
    pub read_bytes_per_sec: u64,
    pub write_bytes_per_sec: u64,
}

impl StorageSnapshot {
    #[allow(dead_code)]
    pub fn placeholder() -> Self {
        Self {
            drives: vec![
                DriveInfo {
                    name: "C:\\".to_string(),
                    used_bytes: 340 * 1024 * 1024 * 1024,
                    total_bytes: 500 * 1024 * 1024 * 1024,
                    used_percent: 68.0,
                    is_low_space: false,
                },
                DriveInfo {
                    name: "D:\\".to_string(),
                    used_bytes: 910 * 1024 * 1024 * 1024,
                    total_bytes: 1000 * 1024 * 1024 * 1024,
                    used_percent: 91.0,
                    is_low_space: true,
                },
            ],
            read_bytes_per_sec: 12_400_000,
            write_bytes_per_sec: 3_200_000,
        }
    }
}

/// Computes usage metrics and low-space status for a single drive.
pub fn compute_drive_info(
    name: String,
    total_bytes: u64,
    available_bytes: u64,
    low_space_threshold_percent: f32,
) -> DriveInfo {
    if total_bytes == 0 {
        return DriveInfo {
            name,
            used_bytes: 0,
            total_bytes: 0,
            used_percent: 0.0,
            is_low_space: false,
        };
    }

    let clamped_avail = available_bytes.min(total_bytes);
    let used_bytes = total_bytes - clamped_avail;
    let used_percent = ((used_bytes as f64 / total_bytes as f64) * 100.0) as f32;
    let free_percent = ((clamped_avail as f64 / total_bytes as f64) * 100.0) as f32;
    let is_low_space = free_percent < low_space_threshold_percent;

    DriveInfo {
        name,
        used_bytes,
        total_bytes,
        used_percent,
        is_low_space,
    }
}

/// Formats a byte count in GB or TB (binary GiB/TiB units for OS consistency).
pub fn format_bytes_gb(bytes: u64) -> String {
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    const TIB: f64 = GIB * 1024.0;
    let b = bytes as f64;
    if b >= TIB {
        format!("{:.1} TB", b / TIB)
    } else {
        format!("{:.0} GB", b / GIB)
    }
}

/// Formats a byte/sec throughput rate cleanly (`B/s`, `KB/s`, `MB/s`, `GB/s`).
pub fn format_rate(bytes_per_sec: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let v = bytes_per_sec as f64;
    if v >= GB {
        format!("{:.1} GB/s", v / GB)
    } else if v >= MB {
        format!("{:.1} MB/s", v / MB)
    } else if v >= KB {
        format!("{:.0} KB/s", v / KB)
    } else {
        format!("{} B/s", bytes_per_sec)
    }
}

/// Converts a byte delta over `elapsed_secs` into bytes/sec, guarding zero/negative intervals.
pub fn calculate_io_rate(delta_bytes: u64, elapsed_secs: f64) -> u64 {
    if elapsed_secs <= 0.0 || !elapsed_secs.is_finite() {
        return 0;
    }
    (delta_bytes as f64 / elapsed_secs).round() as u64
}

#[derive(Clone, Debug, PartialEq)]
pub struct DriveEntry {
    pub name: String,
    pub is_dir: bool,
    pub size_label: String,
}

/// Lists top-level folders and files for a drive mount point (fast, non-recursive).
pub fn list_drive_entries(mount_point: &str, limit: usize) -> Vec<DriveEntry> {
    let Ok(read_dir) = std::fs::read_dir(mount_point) else {
        return Vec::new();
    };
    let mut entries = Vec::new();
    for entry in read_dir.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.is_empty() {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let is_dir = meta.is_dir();
        let size_label = if is_dir {
            "DIR".to_string()
        } else {
            format_file_size(meta.len())
        };
        entries.push(DriveEntry {
            name,
            is_dir,
            size_label,
        });
    }
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    entries.truncate(limit);
    entries
}

pub fn format_file_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let v = bytes as f64;
    if v >= GB {
        format!("{:.1} GB", v / GB)
    } else if v >= MB {
        format!("{:.1} MB", v / MB)
    } else if v >= KB {
        format!("{:.0} KB", v / KB)
    } else {
        format!("{bytes} B")
    }
}

pub struct StorageCollector {
    disks: Disks,
}

impl StorageCollector {
    pub fn new() -> Self {
        Self {
            disks: Disks::new_with_refreshed_list(),
        }
    }

    pub fn collect(
        &mut self,
        low_space_threshold_percent: f32,
        read_bytes_per_sec: u64,
        write_bytes_per_sec: u64,
    ) -> StorageSnapshot {
        // TODO(SMART): Drive health (SMART) requires elevated privileges and
        // OS/vendor-specific IOCTLs or NVMe pass-through; omitted until reliable
        // cross-platform support is feasible.
        self.disks.refresh(true);

        let mut seen_mounts = HashSet::new();
        let mut drives = Vec::new();

        for disk in self.disks.list() {
            let total = disk.total_space();
            if total == 0 {
                continue;
            }
            let mount = disk.mount_point().to_string_lossy().to_string();
            if !seen_mounts.insert(mount.clone()) {
                continue;
            }

            let display_name = if mount.is_empty() {
                disk.name().to_string_lossy().to_string()
            } else {
                mount
            };

            drives.push(compute_drive_info(
                display_name,
                total,
                disk.available_space(),
                low_space_threshold_percent,
            ));
        }

        drives.sort_by(|a, b| a.name.cmp(&b.name));

        StorageSnapshot {
            drives,
            read_bytes_per_sec,
            write_bytes_per_sec,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compute_drive_info_handles_normal_threshold_and_zero() {
        let normal = compute_drive_info("C:\\".into(), 1000, 200, 15.0);
        assert_eq!(normal.used_bytes, 800);
        assert!((normal.used_percent - 80.0).abs() < 0.01);
        assert!(!normal.is_low_space);

        // Exactly at 15% free is not strictly below threshold
        let boundary = compute_drive_info("D:\\".into(), 1000, 150, 15.0);
        assert!(!boundary.is_low_space);

        // Below 15% free triggers low space
        let low = compute_drive_info("E:\\".into(), 1000, 100, 15.0);
        assert!(low.is_low_space);
        assert!((low.used_percent - 90.0).abs() < 0.01);

        let zero = compute_drive_info("Z:\\".into(), 0, 0, 15.0);
        assert_eq!(zero.used_bytes, 0);
        assert!(!zero.is_low_space);
    }

    #[test]
    fn formatting_and_rate_helpers() {
        assert_eq!(format_bytes_gb(500 * 1024 * 1024 * 1024), "500 GB");
        assert_eq!(format_bytes_gb(1536 * 1024 * 1024 * 1024), "1.5 TB");

        assert_eq!(format_rate(512), "512 B/s");
        assert_eq!(format_rate(4096), "4 KB/s");
        assert_eq!(format_rate(12 * 1024 * 1024 + 512 * 1024), "12.5 MB/s");

        assert_eq!(calculate_io_rate(2000, 2.0), 1000);
        assert_eq!(calculate_io_rate(2000, 0.0), 0);
        assert_eq!(format_file_size(500), "500 B");
        assert_eq!(format_file_size(2048), "2 KB");
    }
}
