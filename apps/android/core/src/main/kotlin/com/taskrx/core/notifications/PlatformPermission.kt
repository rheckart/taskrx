package com.taskrx.core.notifications

import uniffi.taskrx_core.androidAlarmSetting as ffiAndroidAlarmSetting
import uniffi.taskrx_core.notificationAuthorization as ffiNotificationAuthorization

/** Exact alarms are a runtime concept from API 31; before it they are granted-equivalent. */
const val EXACT_ALARM_MIN_SDK: Int = 31

/** POST_NOTIFICATIONS is a runtime permission from API 33. */
const val POST_NOTIFICATIONS_MIN_SDK: Int = 33

fun androidAlarmSetting(sdkInt: Int, canScheduleExactAlarms: Boolean): Int =
    ffiAndroidAlarmSetting(sdkInt, canScheduleExactAlarms)

fun notificationAuthorization(
    sdkInt: Int,
    permissionGranted: Boolean,
    notificationsEnabled: Boolean,
    promptShownBefore: Boolean,
): Int = ffiNotificationAuthorization(sdkInt, permissionGranted, notificationsEnabled, promptShownBefore)
