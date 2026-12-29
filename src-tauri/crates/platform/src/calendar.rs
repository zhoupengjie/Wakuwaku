// The local date, YYYY-MM-DD.
pub fn local_date() -> String {
    let (y, m, d, _) = local_now();
    format!("{y:04}-{m:02}-{d:02}")
}

// Local midnight, in ms since 1970.
pub fn local_midnight() -> u64 {
    waku_foundation::now_ms().saturating_sub(local_now().3)
}

// The hour of the day, local time, 0 to 23.
pub fn local_hour() -> usize {
    ((local_now().3 / 3_600_000) as usize).min(23)
}

// The local year, month, day, and ms since midnight (a deadline's countdown
// too: plugins/countdown.rs).
pub fn local_now() -> (u16, u16, u16, u64) {
    #[cfg(windows)]
    {
        use crate::win32::{SystemTime, GetLocalTime};

        let mut t = SystemTime::default();
        // SAFETY: fills our own struct.
        unsafe { GetLocalTime(&mut t) };
        let ms = ((u64::from(t.hour) * 60 + u64::from(t.minute)) * 60 + u64::from(t.second)) * 1000 + u64::from(t.ms);
        (t.year, t.month, t.day, ms)
    }
    #[cfg(unix)]
    {
        // The system's local time (its time zone, summer time and all).
        let now = waku_foundation::now_ms();
        let secs = (now / 1000) as libc::time_t;
        // SAFETY: localtime_r fills our own tm from our own time_t.
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        if unsafe { libc::localtime_r(&secs, &mut tm) }.is_null() {
            return utc_now(now);
        }
        let ms = ((tm.tm_hour as u64 * 60 + tm.tm_min as u64) * 60 + tm.tm_sec as u64) * 1000 + now % 1000;
        ((tm.tm_year + 1900) as u16, (tm.tm_mon + 1) as u16, tm.tm_mday as u16, ms)
    }
    #[cfg(not(any(windows, unix)))]
    {
        utc_now(waku_foundation::now_ms())
    }
}

// The day in UTC, when the local time is not to be had.
#[cfg(not(windows))]
fn utc_now(now: u64) -> (u16, u16, u16, u64) {
    // Days since 1970 to a date (Howard Hinnant's civil_from_days, as crash.rs).
    let z = (now / 86_400_000) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y as u16, m as u16, d as u16, now % 86_400_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_local_date_is_a_real_date() {
        let date = local_date();
        let parts: Vec<u16> = date.split('-').map(|p| p.parse().unwrap()).collect();
        assert_eq!(parts.len(), 3, "{date}");
        assert!(parts[0] >= 2026 && (1..=12).contains(&parts[1]) && (1..=31).contains(&parts[2]), "{date}");
        assert!(waku_foundation::now_ms() - local_midnight() < 86_400_000);
    }

    #[cfg(not(windows))]
    #[test]
    fn the_utc_day_is_counted_from_1970() {
        assert_eq!(utc_now(0), (1970, 1, 1, 0));
        // 2026-10-13T11:20:00.250Z
        assert_eq!(utc_now(1_791_890_400_250), (2026, 10, 13, 40_800_250));
        // 2024-02-29T00:00:00Z, a leap day
        assert_eq!(utc_now(1_709_164_800_000), (2024, 2, 29, 0));
    }
}
