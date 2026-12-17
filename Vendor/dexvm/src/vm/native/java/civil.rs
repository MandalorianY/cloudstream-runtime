//! Shared proleptic-Gregorian civil-date arithmetic (Howard Hinnant's
//! algorithm), used by the java.time shims to break epoch millis into
//! year/month/day/... components and back, entirely in UTC (no DST).

pub(crate) const DAY_MS: i64 = 86_400_000;

/// Java custom GMT offsets, plus the Runtime's existing signed UTC alias.
pub(super) fn fixed_offset_millis(id: &str) -> Option<i32> {
    let signed = id.strip_prefix("GMT").or_else(|| id.strip_prefix("UTC"))?;
    let magnitude = signed.strip_prefix(['+', '-'])?;
    if !magnitude.bytes().all(|b| b.is_ascii_digit() || b == b':') {
        return None;
    }

    let (h, m, s) = match magnitude.split_once(':') {
        Some((h, tail)) => {
            let (m, s) = tail.split_once(':').unwrap_or((tail, "00"));
            (h, m, s)
        }
        None if magnitude.len() > 2 => {
            let (h, m) = magnitude.split_at(magnitude.len() - 2);
            (h, m, "00")
        }
        None => (magnitude, "00", "00"),
    };
    if !(1..=2).contains(&h.len()) || m.len() != 2 || s.len() != 2 {
        return None;
    }
    let (h, m, s): (i32, i32, i32) = (h.parse().ok()?, m.parse().ok()?, s.parse().ok()?);
    if h >= 24 || m >= 60 || s >= 60 {
        return None;
    }
    let sign = if signed.starts_with('-') { -1 } else { 1 };
    Some(sign * (h * 3_600_000 + m * 60_000 + s * 1_000))
}

pub(crate) fn days_from_civil(year: i32, month: i32, day: i32) -> i64 {
    let year = i64::from(year) - i64::from(month <= 2);
    let month0 = i64::from(month) + if month > 2 { -3 } else { 9 };
    epoch_day_from_march(year, month0, i64::from(day))
}

/// Convert March-based fields (March is month zero), without validation.
pub(super) fn epoch_day_from_march(year: i64, month0: i64, day: i64) -> i64 {
    let era = year.div_euclid(400);
    let yoe = year.rem_euclid(400);
    let doy = (153 * month0 + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

pub(crate) fn civil_from_days(days: i64) -> (i32, i32, i32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    year += i64::from(month <= 2);
    (year as i32, month as i32, day as i32)
}

/// (year, month 1-12, day, hour, minute, second, milli) for a UTC epoch-millis instant.
pub(crate) fn components(millis: i64) -> (i32, i32, i32, i32, i32, i32, i32) {
    let days = millis.div_euclid(DAY_MS);
    let day_ms = millis.rem_euclid(DAY_MS);
    let (year, month, day) = civil_from_days(days);
    let hour = (day_ms / 3_600_000) as i32;
    let minute = (day_ms % 3_600_000 / 60_000) as i32;
    let second = (day_ms % 60_000 / 1_000) as i32;
    let milli = (day_ms % 1_000) as i32;
    (year, month, day, hour, minute, second, milli)
}

/// Inverse of `components`: `month0` is a zero-based, unbounded month offset
/// from January of `year` (so passing -1 rolls back into December of the
/// previous year) — this is what lets month/year arithmetic just add deltas
/// and let this function normalize the carry.
pub(crate) fn compose(
    year: i32,
    month0: i32,
    day: i32,
    hour: i32,
    minute: i32,
    second: i32,
    milli: i32,
) -> i64 {
    let year = year + month0.div_euclid(12);
    let month = month0.rem_euclid(12) + 1;
    days_from_civil(year, month, day) * DAY_MS
        + i64::from(hour) * 3_600_000
        + i64::from(minute) * 60_000
        + i64::from(second) * 1_000
        + i64::from(milli)
}

// Numeric pattern fields in year, month, day, hour, minute, second order.
pub(super) const NUMERIC_DATE_DEFAULTS: [i32; 6] = [1970, 1, 1, 0, 0, 0];

pub(super) fn pattern_field(fields: &mut [i32; 6], c: u8) -> Option<&mut i32> {
    let index = match c {
        b'y' | b'Y' => 0,
        b'M' => 1,
        b'd' => 2,
        b'H' => 3,
        b'm' => 4,
        b's' => 5,
        _ => return None,
    };
    Some(&mut fields[index])
}

pub(super) fn read_pattern_number(bytes: &[u8], pos: &mut usize) -> Option<i32> {
    let start = *pos;
    while *pos < bytes.len() && bytes[*pos].is_ascii_digit() && *pos - start < 4 {
        *pos += 1;
    }
    if *pos == start {
        return None;
    }
    std::str::from_utf8(&bytes[start..*pos]).ok()?.parse().ok()
}

// java.text and java.time differ in their handling of short year patterns.
pub(super) fn format_pattern(
    pattern: &str,
    millis: i64,
    format_year: impl Fn(i32, usize) -> String,
) -> String {
    let (year, month, day, hour, minute, second, _) = components(millis);
    let mut out = String::new();
    let pb = pattern.as_bytes();
    let mut pi = 0;
    while pi < pb.len() {
        let c = pb[pi];
        if c == b'\'' {
            pi += 1;
            while pi < pb.len() && pb[pi] != b'\'' {
                out.push(pb[pi] as char);
                pi += 1;
            }
            pi += 1;
            continue;
        }
        let mut run = 1;
        while pi + run < pb.len() && pb[pi + run] == c {
            run += 1;
        }
        match c {
            b'y' | b'Y' => out.push_str(&format_year(year, run)),
            b'M' => out.push_str(&format!("{:0width$}", month, width = run)),
            b'd' => out.push_str(&format!("{:0width$}", day, width = run)),
            b'H' => out.push_str(&format!("{:0width$}", hour, width = run)),
            b'm' => out.push_str(&format!("{:0width$}", minute, width = run)),
            b's' => out.push_str(&format!("{:0width$}", second, width = run)),
            _ => {
                for _ in 0..run {
                    out.push(c as char);
                }
            }
        }
        pi += run;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_roundtrip_handles_leap_days_and_pre_epoch_dates() {
        for ((y, m, d), epoch_day) in [
            ((1970, 1, 1), 0),
            ((2024, 2, 29), 19_782),
            ((1969, 12, 31), -1),
            ((2000, 1, 1), 10_957),
            ((-400, 2, 29), -865_566),
            ((-999_999_999, 1, 1), -365_243_219_162),
            ((999_999_999, 12, 31), 365_241_780_471),
        ] {
            assert_eq!(days_from_civil(y, m, d), epoch_day, "{y}-{m}-{d}");
            assert_eq!(civil_from_days(epoch_day), (y, m, d));
        }
    }
}
