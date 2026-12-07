//! The schedule union and its C#/Room `$type` wire serialization.
//! Kotlin: `core/domain/ScheduleTimes.kt`.

use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Map, Value, json};

use super::reminder::whole;

/// One finite stage in a [`ScheduleTimes::Phased`] regimen.
#[derive(Debug, Clone, PartialEq, uniffi::Record, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhaseRule {
    pub duration_days: i32,
    #[serde(default)]
    pub times: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dose_units: Option<f64>,
}

/// When a Reminder comes due. Times are local `"HH:MM"`; instants are Unix milliseconds.
#[derive(Debug, Clone, PartialEq, uniffi::Enum, serde::Serialize, serde::Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ScheduleTimes {
    /// Fixed local times every day.
    Daily { times: Vec<String> },
    /// Every `hours` hours from `start_at`.
    Interval {
        hours: i32,
        #[serde(rename = "startAt")]
        start_at: i64,
    },
    /// Selected weekdays (Sunday = 0 … Saturday = 6) at fixed local times.
    Weekly {
        #[serde(rename = "daysOfWeek")]
        days_of_week: Vec<i32>,
        times: Vec<String>,
    },
    /// Selected dates (1..31; a date the month lacks lands on its last day) at fixed local times.
    Monthly {
        #[serde(rename = "daysOfMonth")]
        days_of_month: Vec<i32>,
        times: Vec<String>,
    },
    /// One moment, and then never again.
    Once { at: i64 },
    /// No schedule: the Backlog.
    None,
    /// Taken when needed: no Occurrences, only how soon the next dose is allowed.
    AsNeeded {
        #[serde(rename = "minGapMinutes")]
        min_gap_minutes: i32,
        #[serde(rename = "maxPer24h", default, skip_serializing_if = "Option::is_none")]
        max_per_24h: Option<i32>,
    },
    /// Repeating active/off calendar cycle anchored on a civil `"YYYY-MM-DD"` date.
    Cycle {
        #[serde(rename = "anchorDate")]
        anchor_date: String,
        #[serde(rename = "activeDays")]
        active_days: i32,
        #[serde(rename = "offDays")]
        off_days: i32,
        times: Vec<String>,
        #[serde(rename = "doseUnits", default, skip_serializing_if = "Option::is_none")]
        dose_units: Option<f64>,
    },
    /// Ordered finite stages anchored on a civil `"YYYY-MM-DD"` date.
    Phased {
        #[serde(rename = "anchorDate")]
        anchor_date: String,
        phases: Vec<PhaseRule>,
    },
}

/// The month dates a schedule may name.
pub const DAYS_OF_MONTH: std::ops::RangeInclusive<i64> = 1..=31;

/// The span `Date` can represent, in ms either side of the epoch.
pub const MAX_MOMENT_MS: i64 = 8_640_000_000_000_000;

fn is_moment(ms: i64) -> bool {
    (-MAX_MOMENT_MS..=MAX_MOMENT_MS).contains(&ms)
}

const WEEKDAY_NAMES: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

static TIME_ONLY_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^([0-9]{1,2}):([0-9]{2})(?::[0-9]{2}(?:\.[0-9]+)?)?$").unwrap());

static ISO_OFFSET_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^([+-]?[0-9]{4,9})-([0-9]{2})-([0-9]{2})T([0-9]{2}):([0-9]{2}):([0-9]{2})(?:\.([0-9]+))?(Z|([+-])([0-9]{2}):([0-9]{2}))$").unwrap()
});

fn parse_time_only(value: &str) -> Option<String> {
    let caps = TIME_ONLY_PATTERN.captures(value)?;
    let hour: u32 = caps[1].parse().ok()?;
    let minute: u32 = caps[2].parse().ok()?;
    if hour > 23 || minute > 59 {
        return None;
    }
    Some(format!("{hour:02}:{minute:02}"))
}

fn parse_times(value: Option<&Value>) -> Option<Vec<String>> {
    let arr = value?.as_array()?;
    arr.iter()
        .map(|v| parse_time_only(v.as_str()?))
        .collect()
}

fn parse_weekday(value: &Value) -> Option<i32> {
    if let Some(s) = value.as_str() {
        return WEEKDAY_NAMES
            .iter()
            .position(|name| name.eq_ignore_ascii_case(s))
            .map(|i| i as i32);
    }
    let n = whole(Some(value))?;
    (0..=6).contains(&n).then_some(n as i32)
}

fn parse_weekdays(value: Option<&Value>) -> Option<Vec<i32>> {
    value?.as_array()?.iter().map(parse_weekday).collect()
}

fn parse_day_of_month(value: &Value) -> Option<i32> {
    whole(Some(value))
        .filter(|d| DAYS_OF_MONTH.contains(d))
        .map(|d| d as i32)
}

fn parse_days_of_month(value: Option<&Value>) -> Option<Vec<i32>> {
    value?.as_array()?.iter().map(parse_day_of_month).collect()
}

fn parse_hours(value: Option<&Value>) -> Option<i32> {
    whole(value)
        .filter(|n| *n > 0 && *n <= i64::from(i32::MAX))
        .map(|n| n as i32)
}

/// Howard Hinnant's proleptic Gregorian `civil_from_days` (days since 1970-01-01).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    (year, m as u32, d as u32)
}

/// Howard Hinnant's `days_from_civil`.
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = y - i64::from(m <= 2);
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let m = u64::from(m);
    let d = u64::from(d);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + (doe as i64) - 719_468
}

fn is_leap_year(year: i64) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

fn to_iso_string(ms: i64) -> String {
    let days = ms.div_euclid(86_400_000);
    let rem = ms.rem_euclid(86_400_000);
    let hour = rem / 3_600_000;
    let minute = (rem % 3_600_000) / 60_000;
    let second = (rem % 60_000) / 1_000;
    let millis = rem % 1_000;
    let (year, month, day) = civil_from_days(days);
    let year_text = if (0..=9999).contains(&year) {
        format!("{year:04}")
    } else if year < 0 {
        format!("-{:06}", year.abs())
    } else {
        format!("+{year:06}")
    };
    format!("{year_text}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{millis:03}Z")
}

fn parse_instant(value: Option<&Value>) -> Option<i64> {
    let text = value?.as_str()?;
    let caps = ISO_OFFSET_PATTERN.captures(text)?;
    let year: i64 = caps[1].parse().ok()?;
    let month: u32 = caps[2].parse().ok()?;
    let day: u32 = caps[3].parse().ok()?;
    let hour: i64 = caps[4].parse().ok()?;
    let minute: i64 = caps[5].parse().ok()?;
    let second: i64 = caps[6].parse().ok()?;
    if !(1..=12).contains(&month)
        || day == 0
        || day > days_in_month(year, month)
        || !(0..=23).contains(&hour)
        || !(0..=59).contains(&minute)
        || !(0..=59).contains(&second)
    {
        return None;
    }
    let millis: i64 = match caps.get(7).map(|m| m.as_str()) {
        None => 0,
        Some(frac) => {
            let mut padded = frac.chars().take(3).collect::<String>();
            while padded.len() < 3 {
                padded.push('0');
            }
            padded.parse().ok()?
        }
    };
    let offset_ms: i64 = if &caps[8] == "Z" {
        0
    } else {
        let sign: i64 = if &caps[9] == "-" { -1 } else { 1 };
        let oh: i64 = caps[10].parse().ok()?;
        let om: i64 = caps[11].parse().ok()?;
        if oh > 18 || om > 59 {
            return None;
        }
        sign * (oh * 3_600_000 + om * 60_000)
    };
    let days = days_from_civil(year, month, day);
    let utc_ms = days
        .checked_mul(86_400_000)?
        .checked_add(hour * 3_600_000 + minute * 60_000 + second * 1_000 + millis)?
        .checked_sub(offset_ms)?;
    is_moment(utc_ms).then_some(utc_ms)
}

/// Strictly parses an ISO-8601 `"YYYY-MM-DD"` civil calendar date.
pub fn parse_civil_date(raw: &str) -> Option<jiff::civil::Date> {
    let bytes = raw.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    if !bytes[..4].iter().all(u8::is_ascii_digit)
        || !bytes[5..7].iter().all(u8::is_ascii_digit)
        || !bytes[8..10].iter().all(u8::is_ascii_digit)
    {
        return None;
    }
    let year: i16 = raw[..4].parse().ok()?;
    let month: i8 = raw[5..7].parse().ok()?;
    let day: i8 = raw[8..10].parse().ok()?;
    jiff::civil::Date::new(year, month, day).ok()
}

fn parse_civil_date_value(value: Option<&Value>) -> Option<String> {
    let text = value?.as_str()?;
    parse_civil_date(text)?;
    Some(text.to_string())
}

fn parse_opt_dose_units(value: Option<&Value>) -> Option<Option<f64>> {
    match value {
        None | Some(Value::Null) => Some(None),
        Some(v) => {
            let d = v.as_f64()?;
            (d.is_finite() && d > 0.0).then_some(Some(d))
        }
    }
}

fn to_time_only(time: &str) -> Result<String, String> {
    let normalized = parse_time_only(time).ok_or_else(|| {
        format!("Cannot serialize \"{time}\" as a TimeOnly: expected \"HH:MM\".")
    })?;
    Ok(format!("{normalized}:00"))
}

/// Writes the C#/Room `$type` wire shape.
pub fn serialize_schedule_times(schedule: &ScheduleTimes) -> Result<Value, String> {
    match schedule {
        ScheduleTimes::Daily { times } => {
            let formatted: Vec<String> = times.iter().map(|t| to_time_only(t)).collect::<Result<_, _>>()?;
            Ok(json!({ "$type": "DailyTimes", "Times": formatted }))
        }
        ScheduleTimes::Interval { hours, start_at } => Ok(json!({
            "$type": "IntervalTimes",
            "Hours": hours,
            "StartAtUtc": to_iso_string(*start_at),
        })),
        ScheduleTimes::Weekly {
            days_of_week,
            times,
        } => {
            let formatted: Vec<String> = times.iter().map(|t| to_time_only(t)).collect::<Result<_, _>>()?;
            Ok(json!({
                "$type": "WeeklyTimes",
                "DaysOfWeek": days_of_week,
                "Times": formatted,
            }))
        }
        ScheduleTimes::Monthly {
            days_of_month,
            times,
        } => {
            let formatted: Vec<String> = times.iter().map(|t| to_time_only(t)).collect::<Result<_, _>>()?;
            Ok(json!({
                "$type": "MonthlyTimes",
                "DaysOfMonth": days_of_month,
                "Times": formatted,
            }))
        }
        ScheduleTimes::Once { at } => Ok(json!({
            "$type": "OnceTimes",
            "AtUtc": to_iso_string(*at),
        })),
        ScheduleTimes::None => Ok(json!({ "$type": "NoneTimes" })),
        ScheduleTimes::AsNeeded {
            min_gap_minutes,
            max_per_24h,
        } => {
            let mut o = Map::new();
            o.insert("$type".into(), json!("AsNeededTimes"));
            o.insert("MinGapMinutes".into(), json!(min_gap_minutes));
            if let Some(max) = max_per_24h {
                o.insert("MaxPer24h".into(), json!(max));
            }
            Ok(Value::Object(o))
        }
        ScheduleTimes::Cycle {
            anchor_date,
            active_days,
            off_days,
            times,
            dose_units,
        } => {
            if parse_civil_date(anchor_date).is_none() {
                return Err(format!(
                    "Cannot serialize \"{anchor_date}\" as a civil date: expected \"YYYY-MM-DD\"."
                ));
            }
            let formatted: Vec<String> =
                times.iter().map(|t| to_time_only(t)).collect::<Result<_, _>>()?;
            let mut o = Map::new();
            o.insert("$type".into(), json!("CycleTimes"));
            o.insert("AnchorDate".into(), json!(anchor_date));
            o.insert("ActiveDays".into(), json!(active_days));
            o.insert("OffDays".into(), json!(off_days));
            o.insert("Times".into(), json!(formatted));
            if let Some(d) = dose_units {
                if !d.is_finite() || *d <= 0.0 {
                    return Err(format!(
                        "Cannot serialize DoseUnits {d}: expected finite positive number."
                    ));
                }
                o.insert("DoseUnits".into(), json!(d));
            }
            Ok(Value::Object(o))
        }
        ScheduleTimes::Phased {
            anchor_date,
            phases,
        } => {
            if parse_civil_date(anchor_date).is_none() {
                return Err(format!(
                    "Cannot serialize \"{anchor_date}\" as a civil date: expected \"YYYY-MM-DD\"."
                ));
            }
            let mut serialized_phases = Vec::with_capacity(phases.len());
            for phase in phases {
                let formatted: Vec<String> = phase
                    .times
                    .iter()
                    .map(|t| to_time_only(t))
                    .collect::<Result<_, _>>()?;
                let mut p = Map::new();
                p.insert("DurationDays".into(), json!(phase.duration_days));
                p.insert("Times".into(), json!(formatted));
                if let Some(d) = phase.dose_units {
                    if !d.is_finite() || d <= 0.0 {
                        return Err(format!(
                            "Cannot serialize DoseUnits {d}: expected finite positive number."
                        ));
                    }
                    p.insert("DoseUnits".into(), json!(d));
                }
                serialized_phases.push(Value::Object(p));
            }
            Ok(json!({
                "$type": "PhasedTimes",
                "AnchorDate": anchor_date,
                "Phases": serialized_phases,
            }))
        }
    }
}

/// Reads the C#/Room `$type` wire shape back into the domain union.
pub fn parse_schedule_times(value: Option<&Value>) -> Option<ScheduleTimes> {
    let o = value?.as_object()?;
    match o.get("$type")?.as_str()? {
        "DailyTimes" => Some(ScheduleTimes::Daily {
            times: parse_times(o.get("Times"))?,
        }),
        "IntervalTimes" => Some(ScheduleTimes::Interval {
            hours: parse_hours(o.get("Hours"))?,
            start_at: parse_instant(o.get("StartAtUtc"))?,
        }),
        "WeeklyTimes" => Some(ScheduleTimes::Weekly {
            days_of_week: parse_weekdays(o.get("DaysOfWeek"))?,
            times: parse_times(o.get("Times"))?,
        }),
        "MonthlyTimes" => Some(ScheduleTimes::Monthly {
            days_of_month: parse_days_of_month(o.get("DaysOfMonth"))?,
            times: parse_times(o.get("Times"))?,
        }),
        "OnceTimes" => Some(ScheduleTimes::Once {
            at: parse_instant(o.get("AtUtc"))?,
        }),
        "NoneTimes" => Some(ScheduleTimes::None),
        "AsNeededTimes" => {
            let gap = parse_hours(o.get("MinGapMinutes"))?;
            let max = match o.get("MaxPer24h") {
                None => None,
                Some(v) => Some(parse_hours(Some(v))?),
            };
            Some(ScheduleTimes::AsNeeded {
                min_gap_minutes: gap,
                max_per_24h: max,
            })
        }
        "CycleTimes" => {
            let anchor_date = parse_civil_date_value(o.get("AnchorDate"))?;
            let active_days = parse_hours(o.get("ActiveDays"))?;
            let off_days = parse_hours(o.get("OffDays"))?;
            active_days.checked_add(off_days)?;
            let times = parse_times(o.get("Times"))?;
            let dose_units = parse_opt_dose_units(o.get("DoseUnits"))?;
            Some(ScheduleTimes::Cycle {
                anchor_date,
                active_days,
                off_days,
                times,
                dose_units,
            })
        }
        "PhasedTimes" => {
            let anchor_date = parse_civil_date_value(o.get("AnchorDate"))?;
            let arr = o.get("Phases")?.as_array()?;
            let mut phases = Vec::with_capacity(arr.len());
            let mut total_days: i32 = 0;
            for item in arr {
                let p = item.as_object()?;
                let duration_days = parse_hours(p.get("DurationDays"))?;
                total_days = total_days.checked_add(duration_days)?;
                let times = parse_times(p.get("Times"))?;
                let dose_units = parse_opt_dose_units(p.get("DoseUnits"))?;
                phases.push(PhaseRule {
                    duration_days,
                    times,
                    dose_units,
                });
            }
            Some(ScheduleTimes::Phased {
                anchor_date,
                phases,
            })
        }
        _ => None,
    }
}
