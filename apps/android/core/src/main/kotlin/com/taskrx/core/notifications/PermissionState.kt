package com.taskrx.core.notifications

import com.taskrx.core.internal.toDomain
import com.taskrx.core.internal.toFfi
import uniffi.taskrx_core.derivePermissionGap as ffiDerivePermissionGap
import uniffi.taskrx_core.derivePermissionStatus as ffiDerivePermissionStatus
import uniffi.taskrx_core.isExactAlarmGranted as ffiIsExactAlarmGranted
import uniffi.taskrx_core.shouldRequestNotificationPermission as ffiShouldRequestNotificationPermission

const val ANDROID_ALARM_NOT_SUPPORTED: Int = -1
const val ANDROID_ALARM_DISABLED: Int = 0
const val ANDROID_ALARM_ENABLED: Int = 1

const val NOTIFICATION_AUTH_NOT_DETERMINED: Int = -1
const val NOTIFICATION_AUTH_DENIED: Int = 0
const val NOTIFICATION_AUTH_AUTHORIZED: Int = 1
const val NOTIFICATION_AUTH_PROVISIONAL: Int = 2

enum class PermissionStatus(val wire: String) {
    Authorized("authorized"),
    Denied("denied"),
    Partial("partial"),
    Undetermined("undetermined"),
}

data class PermissionSnapshotInput(
    val notificationAuthorization: Int,
    val androidAlarm: Int?,
)

data class PermissionSnapshot(
    val status: PermissionStatus,
    val notificationGranted: Boolean,
    val exactAlarmGranted: Boolean,
)

fun isExactAlarmGranted(alarm: Int?): Boolean = ffiIsExactAlarmGranted(alarm)

fun derivePermissionStatus(input: PermissionSnapshotInput): PermissionSnapshot =
    ffiDerivePermissionStatus(input.toFfi()).toDomain()

enum class PermissionRemedy(val wire: String) {
    Request("request"),
    NotificationSettings("notification-settings"),
    AlarmSettings("alarm-settings"),
}

enum class PermissionSeverity(val wire: String) {
    Blocking("blocking"),
    Degraded("degraded"),
}

data class PermissionGap(
    val severity: PermissionSeverity,
    val title: String,
    val body: String,
    val remedy: PermissionRemedy,
    val remedyLabel: String,
)

data class PermissionGateInput(
    val snapshot: PermissionSnapshot,
    val asked: Boolean,
)

fun shouldRequestNotificationPermission(input: PermissionGateInput): Boolean =
    ffiShouldRequestNotificationPermission(input.toFfi())

fun derivePermissionGap(input: PermissionGateInput): PermissionGap? =
    ffiDerivePermissionGap(input.toFfi())?.toDomain()
