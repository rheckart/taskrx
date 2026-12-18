package com.taskrx.mobile.notifications

import android.content.Intent
import android.util.Log
import com.taskrx.core.domain.normalizeProfileId
import com.taskrx.core.notifications.TapOutcome
import com.taskrx.core.notifications.resolveTap
import com.taskrx.mobile.ui.Routes
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

/**
 * Turns a notification tap into a route, and logs the outcome of EVERY tap. A single-dose or
 * task tap routes to the answer screen (`dose/log`); a merged slot card tap routes to the
 * slot quick-answer screen (`dose/slot`); a notice ping routes to `notices`.
 */
class TapHandler(private val log: (String) -> Unit = { Log.i("tap", it) }) {
    private val pending = MutableStateFlow<String?>(null)

    /** The route a tap asked for and the UI has not yet consumed. */
    val route: StateFlow<String?> = pending

    fun handle(intent: Intent?): TapOutcome {
        if (intent?.action == ACTION_NOTICES) {
            pending.value = NOTICES_ROUTE
            log("[tap] opening $NOTICES_ROUTE")
            return TapOutcome.Open(NOTICES_ROUTE)
        }
        if (intent?.action == ACTION_BATCH) {
            val scheduledTime = intent.getStringExtra(EXTRA_SCHEDULED_TIME)?.toLongOrNull()
            if (scheduledTime == null) {
                log(TapOutcome.NoUsableData.logLine)
                return TapOutcome.NoUsableData
            }
            val profileId = normalizeProfileId(intent.getStringExtra(EXTRA_PROFILE_ID))
            val batchGroup = intent.getStringExtra(EXTRA_BATCH_GROUP)?.trim()?.ifEmpty { null }
            val route = Routes.slot(profileId, scheduledTime, batchGroup)
            pending.value = route
            val outcome = TapOutcome.Open(route)
            log(outcome.logLine)
            return outcome
        }
        val outcome =
            resolveTap(
                isPress = intent?.action == ACTION_TAP,
                action = intent?.action,
                reminderId = intent?.getStringExtra(EXTRA_REMINDER_ID),
                medicationId = intent?.getStringExtra(EXTRA_LEGACY_MEDICATION_ID),
                scheduledTime = intent?.getStringExtra(EXTRA_SCHEDULED_TIME),
            )
        log(outcome.logLine)
        if (outcome is TapOutcome.Navigate) pending.value = outcome.route
        return outcome
    }

    fun consume() {
        pending.value = null
    }

    companion object {
        const val ACTION_TAP = "com.taskrx.mobile.action.NOTIFICATION_TAP"

        /** A merged slot card tap opens the slot quick-answer screen for that group. */
        const val ACTION_BATCH = "com.taskrx.mobile.action.BATCH_TAP"

        /** A notice ping opens the Notices list, which has no Occurrence behind it. */
        const val ACTION_NOTICES = "com.taskrx.mobile.action.NOTICES"
        const val NOTICES_ROUTE = "notices"
        const val EXTRA_REMINDER_ID = "reminderId"
        const val EXTRA_LEGACY_MEDICATION_ID = "medicationId"
        const val EXTRA_SCHEDULED_TIME = "scheduledTime"
        const val EXTRA_PROFILE_ID = "profileId"
        const val EXTRA_BATCH_GROUP = "batchGroup"
    }
}
