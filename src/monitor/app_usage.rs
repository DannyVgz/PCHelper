use std::path::Path;

use chrono::{Datelike, Duration, NaiveDate};
use rusqlite::{params, Connection};

#[derive(Clone, Debug, PartialEq)]
pub struct AppUsageEntry {
    pub app_name: String,
    pub active_seconds: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AppUsageSnapshot {
    pub today: Vec<AppUsageEntry>,
    pub this_week: Vec<AppUsageEntry>,
}

impl AppUsageSnapshot {
    #[allow(dead_code)]
    pub fn placeholder() -> Self {
        Self {
            today: vec![],
            this_week: vec![],
        }
    }
}

/// Returns `true` when the active window should accumulate foreground time.
pub fn should_count_tick(is_locked: bool, idle_secs: u64, idle_threshold_secs: u64) -> bool {
    !is_locked && idle_secs < idle_threshold_secs
}

/// Returns the Monday of the week containing `today`.
pub fn week_start(today: NaiveDate) -> NaiveDate {
    let days_from_monday = today.weekday().num_days_from_monday() as i64;
    today - Duration::days(days_from_monday)
}

/// Formats active duration cleanly (`2h 15m`, `43m`, `25s`).
pub fn format_duration(seconds: u64) -> String {
    let hours = seconds / 3600;
    let mins = (seconds % 3600) / 60;
    let secs = seconds % 60;
    if hours > 0 {
        format!("{hours}h {mins:02}m")
    } else if mins > 0 {
        format!("{mins}m")
    } else {
        format!("{secs}s")
    }
}

pub struct AppUsageStore {
    conn: Connection,
}

impl AppUsageStore {
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let conn = Connection::open(path)?;
        Self::init(conn)
    }

    pub fn open_in_memory() -> rusqlite::Result<Self> {
        let conn = Connection::open_in_memory()?;
        Self::init(conn)
    }

    fn init(conn: Connection) -> rusqlite::Result<Self> {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS app_usage (
                app_name TEXT NOT NULL,
                date TEXT NOT NULL,
                active_seconds INTEGER NOT NULL,
                PRIMARY KEY (app_name, date)
            );",
        )?;
        Ok(Self { conn })
    }

    pub fn record_seconds(
        &self,
        app_name: &str,
        date: NaiveDate,
        seconds: u64,
    ) -> rusqlite::Result<()> {
        if seconds == 0 || app_name.trim().is_empty() {
            return Ok(());
        }
        let date_str = date.format("%Y-%m-%d").to_string();
        self.conn.execute(
            "INSERT INTO app_usage (app_name, date, active_seconds)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(app_name, date) DO UPDATE SET
                 active_seconds = active_seconds + excluded.active_seconds",
            params![app_name, date_str, seconds as i64],
        )?;
        Ok(())
    }

    pub fn top_for_date(
        &self,
        date: NaiveDate,
        limit: usize,
    ) -> rusqlite::Result<Vec<AppUsageEntry>> {
        let date_str = date.format("%Y-%m-%d").to_string();
        let mut stmt = self.conn.prepare(
            "SELECT app_name, active_seconds
             FROM app_usage
             WHERE date = ?1
             ORDER BY active_seconds DESC, app_name ASC
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![date_str, limit as i64], |row| {
            Ok(AppUsageEntry {
                app_name: row.get(0)?,
                active_seconds: row.get::<_, i64>(1)?.max(0) as u64,
            })
        })?;
        rows.collect()
    }

    pub fn top_for_range(
        &self,
        start: NaiveDate,
        end: NaiveDate,
        limit: usize,
    ) -> rusqlite::Result<Vec<AppUsageEntry>> {
        let start_str = start.format("%Y-%m-%d").to_string();
        let end_str = end.format("%Y-%m-%d").to_string();
        let mut stmt = self.conn.prepare(
            "SELECT app_name, SUM(active_seconds) AS total_secs
             FROM app_usage
             WHERE date >= ?1 AND date <= ?2
             GROUP BY app_name
             ORDER BY total_secs DESC, app_name ASC
             LIMIT ?3",
        )?;
        let rows = stmt.query_map(params![start_str, end_str, limit as i64], |row| {
            Ok(AppUsageEntry {
                app_name: row.get(0)?,
                active_seconds: row.get::<_, i64>(1)?.max(0) as u64,
            })
        })?;
        rows.collect()
    }
}

pub struct AppUsageTracker {
    store: AppUsageStore,
}

impl AppUsageTracker {
    pub fn new(store: AppUsageStore) -> Self {
        Self { store }
    }

    pub fn tick(
        &self,
        today: NaiveDate,
        app_name: Option<&str>,
        is_locked: bool,
        idle_secs: u64,
        idle_threshold_secs: u64,
        elapsed_secs: u64,
    ) {
        if !should_count_tick(is_locked, idle_secs, idle_threshold_secs) {
            return;
        }
        if let Some(name) = app_name {
            let _ = self.store.record_seconds(name, today, elapsed_secs);
        }
    }

    pub fn snapshot(&self, today: NaiveDate, limit: usize) -> AppUsageSnapshot {
        let today_list = self.store.top_for_date(today, limit).unwrap_or_default();
        let start = week_start(today);
        let week_list = self
            .store
            .top_for_range(start, today, limit)
            .unwrap_or_default();
        AppUsageSnapshot {
            today: today_list,
            this_week: week_list,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_count_tick_respects_lock_and_idle() {
        assert!(should_count_tick(false, 10, 300));
        assert!(!should_count_tick(true, 0, 300));
        assert!(!should_count_tick(false, 300, 300));
        assert!(!should_count_tick(false, 450, 300));
    }

    #[test]
    fn format_duration_formats_seconds_minutes_hours() {
        assert_eq!(format_duration(42), "42s");
        assert_eq!(format_duration(180), "3m");
        assert_eq!(format_duration(3665), "1h 01m");
    }

    #[test]
    fn sqlite_accumulator_and_week_queries() {
        let store = AppUsageStore::open_in_memory().expect("open_in_memory");
        let tracker = AppUsageTracker::new(store);

        let wed = NaiveDate::from_ymd_opt(2026, 11, 25).unwrap();
        let mon = NaiveDate::from_ymd_opt(2026, 11, 23).unwrap();
        let prev_sun = NaiveDate::from_ymd_opt(2026, 11, 22).unwrap();

        // Previous week should not appear in this_week
        tracker.tick(prev_sun, Some("OldApp"), false, 0, 300, 999);

        // Locked or idle ticks should be ignored
        tracker.tick(wed, Some("Chrome"), true, 0, 300, 10);
        tracker.tick(wed, Some("Chrome"), false, 300, 300, 10);

        // Active ticks accumulate
        tracker.tick(mon, Some("Code"), false, 5, 300, 100);
        tracker.tick(wed, Some("Code"), false, 2, 300, 50);
        tracker.tick(wed, Some("Chrome"), false, 1, 300, 120);

        let snap = tracker.snapshot(wed, 5);
        assert_eq!(snap.today.len(), 2);
        assert_eq!(snap.today[0].app_name, "Chrome");
        assert_eq!(snap.today[0].active_seconds, 120);
        assert_eq!(snap.today[1].app_name, "Code");
        assert_eq!(snap.today[1].active_seconds, 50);

        assert_eq!(snap.this_week.len(), 2);
        assert_eq!(snap.this_week[0].app_name, "Code");
        assert_eq!(snap.this_week[0].active_seconds, 150);
        assert_eq!(snap.this_week[1].app_name, "Chrome");
        assert_eq!(snap.this_week[1].active_seconds, 120);
    }
}
