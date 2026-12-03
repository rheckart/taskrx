//! Natural-language schedule grammar parser (`parser/ScheduleGrammar.kt`).
//!
//! Turns phrases like `"MWF at 09:00"` or `"every day at 8am, 8pm"` into a sorted set of
//! weekdays and `"HH:MM"` times, or reports the exact unparseable tokens.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use regex::Regex;

use super::js_trim;

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ScheduleParseResult {
    Success {
        /// `None` means every day; otherwise a sorted, de-duplicated set of weekdays (`0..=6`).
        days_of_week: Option<Vec<i32>>,
        /// Sorted, de-duplicated `"HH:MM"` times. Empty for a days-only input.
        times: Vec<String>,
    },
    Failure {
        error: String,
        unparseable_tokens: Vec<String>,
    },
}

const GRAMMAR_DAY_NAMES: &[(&str, i32)] = &[
    ("sun", 0),
    ("sunday", 0),
    ("mon", 1),
    ("monday", 1),
    ("tue", 2),
    ("tues", 2),
    ("tuesday", 2),
    ("wed", 3),
    ("wednesday", 3),
    ("thu", 4),
    ("thur", 4),
    ("thurs", 4),
    ("thursday", 4),
    ("fri", 5),
    ("friday", 5),
    ("sat", 6),
    ("saturday", 6),
];

const TWO_CHAR_CODES: &[(&str, i32)] = &[("tu", 2), ("th", 4), ("sa", 6), ("su", 0)];
const ONE_CHAR_CODES: &[(&str, i32)] = &[("m", 1), ("w", 3), ("f", 5)];
const KEYWORDS: &[&str] = &["every", "at", "and", "daily", "day", "weekdays", "weekends"];
const WEEKDAY_DAYS: &[i32] = &[1, 2, 3, 4, 5];
const WEEKEND_DAYS: &[i32] = &[0, 6];

static AM_PM_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^([0-9]{1,2})(?::([0-9]{2}))?[\t\n\x0B\x0C\r \u{00A0}\u{1680}\u{2000}-\u{200A}\u{2028}\u{2029}\u{202F}\u{205F}\u{3000}\u{FEFF}]*(am|pm|a\.m\.|p\.m\.)$",
    )
    .expect("valid AM_PM_PATTERN")
});

static HOUR_MINUTE_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^([0-9]{1,2}):([0-9]{1,2})$").expect("valid HOUR_MINUTE_PATTERN"));

static BARE_HOUR_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[+-]?[0-9]+$").expect("valid BARE_HOUR_PATTERN"));

fn lookup_grammar_day(token: &str) -> Option<i32> {
    GRAMMAR_DAY_NAMES
        .iter()
        .find(|(k, _)| *k == token)
        .map(|(_, d)| *d)
}

fn format_time(hour: i32, minute: i32) -> String {
    format!("{hour:02}:{minute:02}")
}

fn failure(error: impl Into<String>, unparseable_tokens: Vec<String>) -> ScheduleParseResult {
    ScheduleParseResult::Failure {
        error: error.into(),
        unparseable_tokens,
    }
}

fn tokenize(input: &str) -> Vec<String> {
    input
        .to_lowercase()
        .replace(',', " ")
        .split([' ', '\t'])
        .map(js_trim)
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .collect()
}

fn parse_letter_combo(token: &str) -> Option<Vec<i32>> {
    if token.is_empty() || !token.bytes().all(|b| b.is_ascii_lowercase()) {
        return None;
    }
    let bytes = token.as_bytes();
    let mut days = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        if index + 2 <= bytes.len()
            && let Some((_, day)) = TWO_CHAR_CODES
                .iter()
                .find(|(code, _)| code.as_bytes() == &bytes[index..index + 2])
        {
            days.push(*day);
            index += 2;
            continue;
        }
        if let Some((_, day)) = ONE_CHAR_CODES
            .iter()
            .find(|(code, _)| code.as_bytes()[0] == bytes[index])
        {
            days.push(*day);
            index += 1;
            continue;
        }
        return None;
    }
    Some(days)
}

fn parse_time(input: &str) -> Option<String> {
    let token = js_trim(input).to_lowercase();

    if let Some(caps) = AM_PM_PATTERN.captures(&token) {
        let mut hour: i32 = caps[1].parse().ok()?;
        let minute: i32 = caps
            .get(2)
            .and_then(|m| m.as_str().parse().ok())
            .unwrap_or(0);
        let is_pm = caps[3].replace('.', "") == "pm";

        if is_pm && hour < 12 {
            hour += 12;
        }
        if !is_pm && hour == 12 {
            hour = 0;
        }

        if hour < 24 && minute < 60 {
            return Some(format_time(hour, minute));
        }
        return None;
    }

    if let Some(caps) = HOUR_MINUTE_PATTERN.captures(&token) {
        let hour: i32 = caps[1].parse().ok()?;
        let minute: i32 = caps[2].parse().ok()?;
        if hour < 24 && minute < 60 {
            return Some(format_time(hour, minute));
        }
        return None;
    }

    if BARE_HOUR_PATTERN.is_match(&token)
        && let Ok(hour) = token.parse::<i32>()
        && (0..=23).contains(&hour)
    {
        return Some(format_time(hour, 0));
    }

    None
}

/// True when a token looks like schedule grammar (keyword, day name, letter combo, or time).
pub fn is_grammar_token(token: &str) -> bool {
    if js_trim(token).is_empty() {
        return false;
    }
    let normalized = token.to_lowercase();
    if KEYWORDS.contains(&normalized.as_str()) {
        return true;
    }
    if lookup_grammar_day(&normalized).is_some() {
        return true;
    }
    if parse_letter_combo(&normalized).is_some() {
        return true;
    }
    parse_time(&normalized).is_some()
}

/// Parses a schedule phrase into sorted weekdays (`None` = every day) and `"HH:MM"` times.
pub fn parse_schedule_grammar(input: Option<&str>) -> ScheduleParseResult {
    let Some(input) = input else {
        return failure("No schedule text provided.", Vec::new());
    };
    if js_trim(input).is_empty() {
        return failure("No schedule text provided.", Vec::new());
    }

    let tokens = tokenize(input);
    let mut days = BTreeSet::new();
    let mut times = BTreeSet::new();
    let mut unparseable = Vec::new();
    let mut day_spec_seen = false;

    for token in &tokens {
        match token.as_str() {
            "every" | "daily" | "day" => {
                day_spec_seen = true;
                continue;
            }
            "at" | "and" => continue,
            "weekdays" => {
                day_spec_seen = true;
                days.extend(WEEKDAY_DAYS.iter().copied());
                continue;
            }
            "weekends" => {
                day_spec_seen = true;
                days.extend(WEEKEND_DAYS.iter().copied());
                continue;
            }
            _ => {}
        }

        if let Some(named) = lookup_grammar_day(token) {
            day_spec_seen = true;
            days.insert(named);
            continue;
        }

        if let Some(time) = parse_time(token) {
            times.insert(time);
            continue;
        }

        if let Some(combo) = parse_letter_combo(token) {
            day_spec_seen = true;
            days.extend(combo);
            continue;
        }

        unparseable.push(token.clone());
    }

    if !unparseable.is_empty() {
        let joined = unparseable.join(", ");
        return failure(
            format!(
                "Couldn't parse: {joined}. Use a day spec (daily/weekdays/weekends/Mon\u{2026}/MWF) and times like 08:00 or 8am."
            ),
            unparseable,
        );
    }

    if !day_spec_seen && times.is_empty() {
        return failure(
            "Couldn't parse the schedule. Try 'daily at 08:00' or 'MWF at 09:00'.",
            tokens,
        );
    }

    ScheduleParseResult::Success {
        days_of_week: (day_spec_seen && !days.is_empty()).then(|| days.into_iter().collect()),
        times: times.into_iter().collect(),
    }
}
