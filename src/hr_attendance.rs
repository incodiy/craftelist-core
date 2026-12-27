//! Pure HR attendance domain logic (`ADR-024`, `PRD-F-30`).
//!
//! Handles cross-midnight shift work-date resolution, grace-adjusted late minutes,
//! kiosk PIN lockout escalation, and masked PII hints without I/O.

use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime};

use crate::CoreError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShiftTiming {
    pub start_time: NaiveTime,
    pub end_time: NaiveTime,
    pub crosses_midnight: bool,
    pub grace_minutes_late: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AttendanceCalcResult {
    pub shift_work_date: NaiveDate,
    pub late_minutes: i32,
}

/// Validates a kiosk numeric PIN (4 to 8 ASCII digits).
pub fn validate_kiosk_pin(pin: &str) -> Result<(), CoreError> {
    let trimmed = pin.trim();
    if trimmed.len() < 4 || trimmed.len() > 8 || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return Err(CoreError::InvalidInput(
            "PIN kiosk wajib terdiri dari 4 sampai 8 digit angka".to_owned(),
        ));
    }
    Ok(())
}

/// Produces a safe masked hint retaining only the trailing `keep_last` characters (e.g. `••••0123`).
pub fn mask_pii_hint(raw: &str, keep_last: usize) -> String {
    let cleaned = raw.trim();
    let chars: Vec<char> = cleaned.chars().collect();
    if chars.is_empty() {
        return String::new();
    }
    if chars.len() <= keep_last {
        return format!("••••{}", cleaned);
    }
    let tail: String = chars[chars.len() - keep_last..].iter().collect();
    format!("••••{tail}")
}

/// Resolves the canonical `shift_work_date` and grace-adjusted `late_minutes`.
///
/// For overnight shifts (`crosses_midnight = true`, e.g. `22:00 -> 06:00`), a clock-in
/// occurring after midnight up to `end_time + 4h` is anchored to the previous calendar day.
pub fn compute_attendance_timing(
    local_event_dt: NaiveDateTime,
    shift: ShiftTiming,
) -> AttendanceCalcResult {
    let cal_date = local_event_dt.date();
    let cal_time = local_event_dt.time();

    let shift_work_date = if shift.crosses_midnight && cal_time < shift.start_time {
        let end_plus_buf = (NaiveDateTime::new(cal_date, shift.end_time) + Duration::hours(4)).time();
        let wraps_past_midnight = cal_time <= end_plus_buf || cal_time <= shift.end_time;
        if wraps_past_midnight {
            cal_date.pred_opt().unwrap_or(cal_date)
        } else {
            cal_date
        }
    } else {
        cal_date
    };

    let scheduled_start = NaiveDateTime::new(shift_work_date, shift.start_time);
    let diff_minutes = (local_event_dt - scheduled_start).num_minutes();
    let grace = i64::from(shift.grace_minutes_late.max(0));
    let late_minutes = if diff_minutes > grace {
        (diff_minutes - grace).min(i64::from(i32::MAX)) as i32
    } else {
        0
    };

    AttendanceCalcResult {
        shift_work_date,
        late_minutes,
    }
}

/// Computes next PIN lockout state after a failed verification attempt.
pub fn next_pin_lockout_state(
    current_failures: i32,
    max_attempts: i32,
) -> (i32, bool) {
    let next = current_failures.saturating_add(1);
    let locked = next >= max_attempts.max(1);
    (next, locked)
}

/// Returns whether a calendar date falls inside December (annual PPh 21 true-up month).
pub fn is_december(date: NaiveDate) -> bool {
    date.month() == 12
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cross_midnight_shift_anchors_previous_work_date() {
        let shift = ShiftTiming {
            start_time: NaiveTime::from_hms_opt(22, 0, 0).unwrap(),
            end_time: NaiveTime::from_hms_opt(6, 0, 0).unwrap(),
            crosses_midnight: true,
            grace_minutes_late: 10,
        };
        let after_midnight = NaiveDate::from_ymd_opt(2026, 12, 28)
            .unwrap()
            .and_hms_opt(0, 15, 0)
            .unwrap();
        let res = compute_attendance_timing(after_midnight, shift);
        assert_eq!(
            res.shift_work_date,
            NaiveDate::from_ymd_opt(2026, 12, 27).unwrap()
        );
        assert_eq!(res.late_minutes, 125);

        let before_midnight_grace = NaiveDate::from_ymd_opt(2026, 12, 27)
            .unwrap()
            .and_hms_opt(22, 9, 0)
            .unwrap();
        let res2 = compute_attendance_timing(before_midnight_grace, shift);
        assert_eq!(
            res2.shift_work_date,
            NaiveDate::from_ymd_opt(2026, 12, 27).unwrap()
        );
        assert_eq!(res2.late_minutes, 0);
    }

    #[test]
    fn day_shift_grace_and_pin_helpers() {
        let shift = ShiftTiming {
            start_time: NaiveTime::from_hms_opt(8, 0, 0).unwrap(),
            end_time: NaiveTime::from_hms_opt(16, 0, 0).unwrap(),
            crosses_midnight: false,
            grace_minutes_late: 15,
        };
        let dt = NaiveDate::from_ymd_opt(2026, 12, 28)
            .unwrap()
            .and_hms_opt(8, 35, 0)
            .unwrap();
        let res = compute_attendance_timing(dt, shift);
        assert_eq!(res.shift_work_date, NaiveDate::from_ymd_opt(2026, 12, 28).unwrap());
        assert_eq!(res.late_minutes, 20);

        assert!(validate_kiosk_pin("1234").is_ok());
        assert!(validate_kiosk_pin("12a4").is_err());
        assert!(validate_kiosk_pin("12").is_err());
        assert_eq!(mask_pii_hint("3171234567890123", 4), "••••0123");
        assert_eq!(next_pin_lockout_state(4, 5), (5, true));
        assert_eq!(next_pin_lockout_state(2, 5), (3, false));
        assert!(is_december(NaiveDate::from_ymd_opt(2026, 12, 1).unwrap()));
    }
}
