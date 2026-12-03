//! `instance-id` and `schedule`.

use serde_json::{Value, json};
use taskrx_core::domain::instance_id_for;
use taskrx_core::schedule::{
    ScheduledOccurrence, latest_occurrence_before, next_occurrences,
};

use super::fixture_docs::reminder_from_fixture;
use super::{Outcome, field, int, text, unknown_call, zone};

pub fn instance_id(input: &Value) -> Outcome {
    Ok(json!(instance_id_for(
        text(input, "reminderId")?,
        int(input, "scheduledTime")?
    )))
}

fn occurrence(o: &ScheduledOccurrence) -> Value {
    json!({ "occurrenceId": o.occurrence_id, "reminderId": o.reminder_id, "name": o.name, "dosage": o.dosage, "fireAt": o.fire_at })
}

/// A fixture reminder document as the rules read it.
pub fn reminder(doc: &Value) -> Result<taskrx_core::domain::Reminder, String> {
    reminder_from_fixture(doc)
}

/// `schedule`: the Occurrence engine.
pub fn occurrences(input: &Value) -> Outcome {
    let tz = zone(input)?;
    let r = reminder(field(input, "reminder")?)?;
    match text(input, "call")? {
        "nextOccurrences" => Ok(
            match next_occurrences(&r, int(input, "fromMs")?, int(input, "count")?, &tz) {
                Ok(list) => Value::Array(list.iter().map(occurrence).collect()),
                Err(_) => json!({ "refused": "invalidArgument" }),
            },
        ),
        "latestOccurrenceBefore" => Ok(latest_occurrence_before(&r, int(input, "now")?, &tz)
            .map_or(Value::Null, |o| occurrence(&o))),
        _ => unknown_call(input),
    }
}
