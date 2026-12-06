//! Notification tap -> answer screen. Kotlin: `core/notifications/Tap.kt`.

pub const ANSWER_ROUTE: &str = "dose/log";

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TapTarget {
    pub reminder_id: String,
    pub scheduled_time: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum TapOutcome {
    Ignored { action: Option<String> },
    NoUsableData,
    Navigate { target: TapTarget, route: String },
    Open { route: String },
}

impl TapOutcome {
    pub fn log_line(&self) -> String {
        match self {
            Self::Ignored { action } => match action {
                Some(a) => format!("[tap] ignored: action={a}"),
                None => "[tap] ignored: action=null".to_string(),
            },
            Self::NoUsableData => "[tap] press with no usable dose data".to_string(),
            Self::Navigate { route, .. } => format!("[tap] navigating to {route}"),
            Self::Open { route } => format!("[tap] opening {route}"),
        }
    }
}

/// Percent-encoding matching `URLEncoder.encode(value, "UTF-8").replace("+", "%20")`.
fn encode_component(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.as_bytes() {
        match *byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'*' => {
                out.push(*byte as char);
            }
            b' ' => out.push_str("%20"),
            b => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

pub fn answer_route(target: &TapTarget) -> String {
    format!(
        "{ANSWER_ROUTE}?reminderId={}&scheduledTime={}",
        encode_component(&target.reminder_id),
        target.scheduled_time
    )
}

pub fn resolve_tap(
    is_press: bool,
    action: Option<&str>,
    reminder_id: Option<&str>,
    medication_id: Option<&str>,
    scheduled_time: Option<&str>,
) -> TapOutcome {
    if !is_press {
        return TapOutcome::Ignored {
            action: action.map(str::to_string),
        };
    }
    let id = reminder_id.or(medication_id);
    let time = scheduled_time.and_then(|s| s.parse::<i64>().ok());
    let (Some(id), Some(time)) = (id, time) else {
        return TapOutcome::NoUsableData;
    };
    let target = TapTarget {
        reminder_id: id.to_string(),
        scheduled_time: time,
    };
    let route = answer_route(&target);
    TapOutcome::Navigate { target, route }
}
