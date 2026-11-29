use std::time::Duration;
use sysinfo::{Components, Pid, ProcessRefreshKind, ProcessesToUpdate, System};

use super::storage::calculate_io_rate;

#[derive(Clone, Debug, PartialEq)]
pub struct ProcessStat {
    pub pid: u32,
    pub name: String,
    pub cpu_percent: f32,
    pub memory_mb: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PerformanceSnapshot {
    pub cpu_percent: f32,
    pub per_core_percent: Vec<f32>,
    pub ram_used_bytes: u64,
    pub ram_total_bytes: u64,
    pub gpu_summary: String,
    pub temp_summary: Option<String>,
    pub top_cpu: Vec<ProcessStat>,
    pub top_ram: Vec<ProcessStat>,
}

impl PerformanceSnapshot {
    #[allow(dead_code)]
    pub fn placeholder() -> Self {
        Self {
            cpu_percent: 24.5,
            per_core_percent: vec![18.0, 42.0, 15.0, 31.0, 22.0, 19.0, 28.0, 21.0],
            ram_used_bytes: 9_600_000_000,
            ram_total_bytes: 16_000_000_000,
            gpu_summary: "N/A".to_string(),
            temp_summary: None,
            top_cpu: vec![ProcessStat {
                pid: 0,
                name: "Code.exe".to_string(),
                cpu_percent: 8.4,
                memory_mb: 640,
            }],
            top_ram: vec![ProcessStat {
                pid: 0,
                name: "chrome.exe".to_string(),
                cpu_percent: 3.1,
                memory_mb: 1420,
            }],
        }
    }
}

/// Normalizes sysinfo's multi-core process CPU% by core count and clamps to 0..=100.
pub fn normalize_cpu_percent(raw_percent: f32, core_count: usize) -> f32 {
    if !raw_percent.is_finite() || raw_percent < 0.0 {
        return 0.0;
    }
    (raw_percent / core_count.max(1) as f32).clamp(0.0, 100.0)
}

/// Filters out idle pseudo-processes and returns `(top_cpu, top_ram)` sorted descending.
pub fn select_top_processes(
    procs: Vec<ProcessStat>,
    limit: usize,
) -> (Vec<ProcessStat>, Vec<ProcessStat>) {
    let filtered: Vec<ProcessStat> = procs
        .into_iter()
        .filter(|p| {
            let trimmed = p.name.trim();
            !trimmed.is_empty()
                && !trimmed.eq_ignore_ascii_case("System Idle Process")
                && !trimmed.eq_ignore_ascii_case("Idle")
        })
        .collect();

    let mut by_cpu = filtered.clone();
    by_cpu.sort_by(|a, b| {
        b.cpu_percent
            .partial_cmp(&a.cpu_percent)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    by_cpu.truncate(limit);

    let mut by_ram = filtered;
    by_ram.sort_by(|a, b| b.memory_mb.cmp(&a.memory_mb));
    by_ram.truncate(limit);

    (by_cpu, by_ram)
}

pub struct PerformanceCollector {
    system: System,
    components: Components,
}

impl PerformanceCollector {
    pub fn new() -> Self {
        let mut system = System::new();
        system.refresh_cpu_usage();
        system.refresh_memory();
        Self {
            system,
            components: Components::new_with_refreshed_list(),
        }
    }

    pub fn warmup_interval() -> Duration {
        sysinfo::MINIMUM_CPU_UPDATE_INTERVAL
    }

    /// Takes the initial baseline sample so the next `collect` has two spaced samples.
    pub fn prime(&mut self) {
        self.system.refresh_cpu_usage();
        self.system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing()
                .with_cpu()
                .with_memory()
                .with_disk_usage(),
        );
    }

    /// Collects performance stats plus aggregated disk `(read_bps, write_bps)`.
    pub fn collect(&mut self, elapsed_secs: f64) -> (PerformanceSnapshot, u64, u64) {
        self.system.refresh_cpu_usage();
        self.system.refresh_memory();
        self.system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing()
                .with_cpu()
                .with_memory()
                .with_disk_usage(),
        );
        self.components.refresh(true);

        let cpu_percent = self.system.global_cpu_usage().clamp(0.0, 100.0);
        let per_core_percent: Vec<f32> = self
            .system
            .cpus()
            .iter()
            .map(|c| c.cpu_usage().clamp(0.0, 100.0))
            .collect();
        let core_count = per_core_percent.len().max(1);

        let ram_used_bytes = self.system.used_memory();
        let ram_total_bytes = self.system.total_memory();

        let mut total_read_delta = 0u64;
        let mut total_write_delta = 0u64;
        let mut procs = Vec::new();

        for (pid, process) in self.system.processes() {
            let io = process.disk_usage();
            total_read_delta = total_read_delta.saturating_add(io.read_bytes);
            total_write_delta = total_write_delta.saturating_add(io.written_bytes);

            procs.push(ProcessStat {
                pid: pid.as_u32(),
                name: process.name().to_string_lossy().to_string(),
                cpu_percent: normalize_cpu_percent(process.cpu_usage(), core_count),
                memory_mb: process.memory() / (1024 * 1024),
            });
        }

        let (top_cpu, top_ram) = select_top_processes(procs, 5);
        let read_bps = calculate_io_rate(total_read_delta, elapsed_secs);
        let write_bps = calculate_io_rate(total_write_delta, elapsed_secs);

        let gpu_summary = crate::platform::gpu_summary().unwrap_or_else(|| "N/A".to_string());
        let temp_summary = self.best_effort_temp();

        let snapshot = PerformanceSnapshot {
            cpu_percent,
            per_core_percent,
            ram_used_bytes,
            ram_total_bytes,
            gpu_summary,
            temp_summary,
            top_cpu,
            top_ram,
        };

        (snapshot, read_bps, write_bps)
    }

    fn best_effort_temp(&self) -> Option<String> {
        let mut preferred: Option<f32> = None;
        let mut fallback: Option<f32> = None;

        for comp in self.components.list() {
            let Some(temp) = comp.temperature() else {
                continue;
            };
            if !temp.is_finite() || temp <= 0.0 || temp >= 150.0 {
                continue;
            }
            let label = comp.label().to_ascii_lowercase();
            if label.contains("cpu") || label.contains("package") || label.contains("core") {
                preferred = Some(temp);
                break;
            }
            if fallback.is_none() {
                fallback = Some(temp);
            }
        }

        preferred.or(fallback).map(|t| format!("{:.0}°C", t))
    }
}

/// Terminates a process by PID, refusing to kill PCHelper itself.
pub fn kill_process(pid: u32) -> bool {
    if pid == 0 || pid == std::process::id() {
        return false;
    }
    let mut sys = System::new();
    let target = Pid::from_u32(pid);
    sys.refresh_processes(ProcessesToUpdate::Some(&[target]), true);
    sys.process(target).is_some_and(|p| p.kill())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_cpu_clamps_and_divides_by_cores() {
        assert!((normalize_cpu_percent(200.0, 8) - 25.0).abs() < 0.01);
        assert!((normalize_cpu_percent(1200.0, 4) - 100.0).abs() < 0.01);
        assert!((normalize_cpu_percent(-5.0, 4) - 0.0).abs() < 0.01);
        assert!((normalize_cpu_percent(50.0, 0) - 50.0).abs() < 0.01);
    }

    #[test]
    fn select_top_processes_filters_idle_and_sorts() {
        let input = vec![
            ProcessStat { pid: 1, name: "System Idle Process".into(), cpu_percent: 95.0, memory_mb: 1 },
            ProcessStat { pid: 2, name: "Idle".into(), cpu_percent: 80.0, memory_mb: 1 },
            ProcessStat { pid: 3, name: "a".into(), cpu_percent: 10.0, memory_mb: 100 },
            ProcessStat { pid: 4, name: "b".into(), cpu_percent: 30.0, memory_mb: 500 },
            ProcessStat { pid: 5, name: "c".into(), cpu_percent: 20.0, memory_mb: 900 },
            ProcessStat { pid: 6, name: "d".into(), cpu_percent: 5.0, memory_mb: 300 },
            ProcessStat { pid: 7, name: "e".into(), cpu_percent: 15.0, memory_mb: 200 },
            ProcessStat { pid: 8, name: "f".into(), cpu_percent: 25.0, memory_mb: 700 },
        ];

        let (top_cpu, top_ram) = select_top_processes(input, 5);
        assert_eq!(top_cpu.len(), 5);
        assert_eq!(top_ram.len(), 5);
        assert_eq!(top_cpu[0].name, "b");
        assert_eq!(top_cpu[1].name, "f");
        assert_eq!(top_ram[0].name, "c");
        assert_eq!(top_ram[1].name, "f");
        assert!(top_cpu.iter().all(|p| !p.name.contains("Idle")));
    }
}
