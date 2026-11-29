use std::collections::VecDeque;

use sysinfo::Networks;

use super::storage::calculate_io_rate;

const HISTORY_LEN: usize = 16;

#[derive(Clone, Debug, PartialEq)]
pub struct NetworkSnapshot {
    pub download_bytes_per_sec: u64,
    pub upload_bytes_per_sec: u64,
    pub history_normalized: Vec<f32>,
    pub ping_ms: Option<u32>,
    pub ping_enabled: bool,
}

impl NetworkSnapshot {
    #[allow(dead_code)]
    pub fn placeholder() -> Self {
        Self {
            download_bytes_per_sec: 0,
            upload_bytes_per_sec: 0,
            history_normalized: vec![0.0; HISTORY_LEN],
            ping_ms: None,
            ping_enabled: false,
        }
    }
}

/// Normalizes rolling throughput samples into `0.0..=1.0` relative to peak or `min_scale_bps`.
pub fn normalize_history(samples: &VecDeque<u64>, min_scale_bps: u64) -> Vec<f32> {
    let peak = samples
        .iter()
        .copied()
        .max()
        .unwrap_or(0)
        .max(min_scale_bps.max(1));
    samples
        .iter()
        .map(|&v| ((v as f64 / peak as f64) as f32).clamp(0.0, 1.0))
        .collect()
}

/// Parses `time=12.3 ms` from `/sbin/ping` output (used on macOS).
pub fn parse_ping_ms(output: &str) -> Option<u32> {
    let idx = output.find("time=")?;
    let rest = &output[idx + 5..];
    let num_str: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    let val: f64 = num_str.parse().ok()?;
    Some(val.round().max(0.0) as u32)
}

pub struct NetworkCollector {
    networks: Networks,
    history: VecDeque<u64>,
}

impl NetworkCollector {
    pub fn new() -> Self {
        let networks = Networks::new_with_refreshed_list();
        let mut history = VecDeque::with_capacity(HISTORY_LEN);
        for _ in 0..HISTORY_LEN {
            history.push_back(0);
        }
        Self { networks, history }
    }

    pub fn collect(
        &mut self,
        elapsed_secs: f64,
        ping_enabled: bool,
        ping_ms: Option<u32>,
    ) -> NetworkSnapshot {
        self.networks.refresh(true);

        let mut rx_delta = 0u64;
        let mut tx_delta = 0u64;

        for (iface, data) in self.networks.iter() {
            let lower = iface.to_ascii_lowercase();
            if lower == "lo" || lower.contains("loopback") {
                continue;
            }
            rx_delta = rx_delta.saturating_add(data.received());
            tx_delta = tx_delta.saturating_add(data.transmitted());
        }

        let download_bytes_per_sec = calculate_io_rate(rx_delta, elapsed_secs);
        let upload_bytes_per_sec = calculate_io_rate(tx_delta, elapsed_secs);
        let combined = download_bytes_per_sec.saturating_add(upload_bytes_per_sec);

        if self.history.len() >= HISTORY_LEN {
            self.history.pop_front();
        }
        self.history.push_back(combined);

        NetworkSnapshot {
            download_bytes_per_sec,
            upload_bytes_per_sec,
            history_normalized: normalize_history(&self.history, 64 * 1024),
            ping_ms,
            ping_enabled,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_history_scales_by_peak_and_floor() {
        let mut q = VecDeque::from([0u64, 50_000, 100_000]);
        let res = normalize_history(&q, 100_000);
        assert!((res[0] - 0.0).abs() < 0.01);
        assert!((res[1] - 0.5).abs() < 0.01);
        assert!((res[2] - 1.0).abs() < 0.01);

        q.push_back(200_000);
        let res2 = normalize_history(&q, 100_000);
        assert!((res2[2] - 0.5).abs() < 0.01);
        assert!((res2[3] - 1.0).abs() < 0.01);
    }

    #[test]
    fn parse_ping_ms_extracts_latency() {
        let sample = "64 bytes from 1.1.1.1: icmp_seq=0 ttl=57 time=14.621 ms";
        assert_eq!(parse_ping_ms(sample), Some(15));
        assert_eq!(parse_ping_ms("Request timeout"), None);
    }
}
