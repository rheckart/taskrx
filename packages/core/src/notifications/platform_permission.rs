//! Maps what Android reports onto numeric permission constants.
//! Kotlin: `core/notifications/PlatformPermission.kt`.

use super::permission_state::{
    ANDROID_ALARM_DISABLED, ANDROID_ALARM_ENABLED, ANDROID_ALARM_NOT_SUPPORTED,
    NOTIFICATION_AUTH_AUTHORIZED, NOTIFICATION_AUTH_DENIED, NOTIFICATION_AUTH_NOT_DETERMINED,
};

pub const EXACT_ALARM_MIN_SDK: i32 = 31;
pub const POST_NOTIFICATIONS_MIN_SDK: i32 = 33;

pub fn android_alarm_setting(sdk_int: i32, can_schedule_exact_alarms: bool) -> i32 {
    if sdk_int < EXACT_ALARM_MIN_SDK {
        ANDROID_ALARM_NOT_SUPPORTED
    } else if can_schedule_exact_alarms {
        ANDROID_ALARM_ENABLED
    } else {
        ANDROID_ALARM_DISABLED
    }
}

pub fn notification_authorization(
    sdk_int: i32,
    permission_granted: bool,
    notifications_enabled: bool,
    prompt_shown_before: bool,
) -> i32 {
    let granted = sdk_int < POST_NOTIFICATIONS_MIN_SDK || permission_granted;
    if granted && notifications_enabled {
        NOTIFICATION_AUTH_AUTHORIZED
    } else if granted || prompt_shown_before {
        NOTIFICATION_AUTH_DENIED
    } else {
        NOTIFICATION_AUTH_NOT_DETERMINED
    }
}
