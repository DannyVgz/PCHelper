use sysinfo::System;

#[derive(Clone, Debug, PartialEq)]
pub struct SystemInfoSnapshot {
    pub model: String,
    pub os_label: String,
    pub cpu_name: String,
    pub cpu_detail: String,
    pub ram_detail: String,
    pub gpu_detail: String,
    pub arch_host: String,
}

pub fn format_freq_ghz(mhz: u64) -> String {
    if mhz == 0 {
        "N/A".to_string()
    } else if mhz >= 1000 {
        format!("{:.2} GHz", mhz as f64 / 1000.0)
    } else {
        format!("{mhz} MHz")
    }
}

pub fn collect_system_info() -> SystemInfoSnapshot {
    let mut sys = System::new();
    sys.refresh_cpu_all();
    sys.refresh_memory();

    let model = crate::platform::hardware_model().unwrap_or_else(|| "Unknown".to_string());
    let os_name = System::name().unwrap_or_else(|| std::env::consts::OS.to_string());
    let os_ver = System::os_version().unwrap_or_default();
    let os_label = if os_ver.is_empty() {
        os_name
    } else {
        format!("{os_name} {os_ver}")
    };

    let cpus = sys.cpus();
    let cpu_name = cpus
        .first()
        .map(|c| c.brand().trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Unknown CPU".to_string());
    let phys_cores = sys.physical_core_count().unwrap_or(0);
    let logical = cpus.len();
    let freq_mhz = cpus.first().map(|c| c.frequency()).unwrap_or(0);
    let cpu_detail = format!(
        "{}C / {}T  @  {}",
        phys_cores,
        logical,
        format_freq_ghz(freq_mhz)
    );

    let total_gb = sys.total_memory() as f64 / (1024.0 * 1024.0 * 1024.0);
    let ram_detail = format!("{total_gb:.1} GB Total");

    let gpu_detail = crate::platform::gpu_adapter_info().unwrap_or_else(|| "N/A".to_string());

    let host = System::host_name().unwrap_or_else(|| "localhost".to_string());
    let arch_host = format!("{}  |  {}", std::env::consts::ARCH, host);

    SystemInfoSnapshot {
        model,
        os_label,
        cpu_name,
        cpu_detail,
        ram_detail,
        gpu_detail,
        arch_host,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_freq_ghz_formats_mhz_and_ghz() {
        assert_eq!(format_freq_ghz(0), "N/A");
        assert_eq!(format_freq_ghz(800), "800 MHz");
        assert_eq!(format_freq_ghz(3600), "3.60 GHz");
    }
}
