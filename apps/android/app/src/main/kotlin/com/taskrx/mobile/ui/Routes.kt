package com.taskrx.mobile.ui

import android.net.Uri
import androidx.annotation.StringRes
import com.taskrx.core.notifications.ANSWER_ROUTE
import com.taskrx.core.notifications.TapTarget
import com.taskrx.core.notifications.answerRoute
import com.taskrx.mobile.R

/**
 * Every destination in the app. Route NAMES follow the Expo app's paths, because the device
 * harness and a notification tap name them: the answer route's path and its parameters are
 * :core's (`answerRoute`), the same string a notification tap resolves to.
 */
object Routes {
    const val TODAY = "today"
    const val ADD = "add"
    const val NEW_TASK = "tasks/new"
    const val NEW_MEDICATION = "meds/new"
    const val ADD_DOSE = "dose/add"
    const val BACKLOG = "backlog"
    const val HISTORY = "dose/history"
    const val CATCH_UP = "catchup"
    const val REMINDERS = "meds"
    const val ADHERENCE = "adherence"
    const val SUPPLIES = "refill"
    const val DRUG_SEARCH = "meds/search"
    const val BARCODE_SCAN = "meds/scan"
    const val SYNC_PROBLEMS = "sync/problems"
    const val SETTINGS = "settings"
    const val NOTICES = "notices"
    const val SPACING_RULES = "spacing"
    const val PLANS = "plans"
    const val APPOINTMENTS = "appointments"
    const val SHARE = "share"
    const val SLOT_ROUTE = "dose/slot"

    const val ARG_NAME = "name"
    const val ARG_NOTES = "notes"
    const val ARG_AT = "at"
    const val ARG_TEXT = "text"
    const val ARG_DOSAGE = "dosage"
    const val ARG_RXCUI = "rxcui"
    const val ARG_EDIT_ID = "id"
    const val ARG_PROFILE_ID = "profileId"
    const val ARG_BATCH_GROUP = "batchGroup"

    /** The share intake screen, seeded directly from the shared text argument. */
    const val SHARE_PATTERN = "$SHARE?$ARG_TEXT={$ARG_TEXT}"

    /** The task form, optionally pre-filled from shared or highlighted text. */
    const val NEW_TASK_PATTERN = "$NEW_TASK?$ARG_NAME={$ARG_NAME}&$ARG_NOTES={$ARG_NOTES}&$ARG_AT={$ARG_AT}"

    /** The medication form, optionally started from a drug-search pick or barcode scan. */
    const val NEW_MEDICATION_PATTERN = "$NEW_MEDICATION?$ARG_NAME={$ARG_NAME}&$ARG_DOSAGE={$ARG_DOSAGE}&$ARG_RXCUI={$ARG_RXCUI}"

    const val EDIT_PATTERN = "reminders/{$ARG_EDIT_ID}/edit"

    fun edit(reminderId: String): String = "reminders/${Uri.encode(reminderId)}/edit"

    /** The share screen pre-filled with incoming shared text. */
    fun share(text: String): String = "$SHARE?$ARG_TEXT=${Uri.encode(text)}"

    /** The task form pre-filled with a name, optional notes, and optional suggested moment. */
    fun newTask(name: String = "", notes: String = "", at: Long? = null): String {
        val params =
            buildList {
                if (name.isNotEmpty()) add("$ARG_NAME=${Uri.encode(name)}")
                if (notes.isNotEmpty()) add("$ARG_NOTES=${Uri.encode(notes)}")
                if (at != null) add("$ARG_AT=$at")
            }
        return if (params.isEmpty()) NEW_TASK else "$NEW_TASK?${params.joinToString("&")}"
    }

    /** The medication form with a picked or scanned drug filled in. */
    fun newMedication(name: String = "", rxcui: String? = null, dosage: String? = null): String {
        val params =
            buildList {
                if (name.isNotEmpty()) add("$ARG_NAME=${Uri.encode(name)}")
                if (!dosage.isNullOrEmpty()) add("$ARG_DOSAGE=${Uri.encode(dosage)}")
                if (!rxcui.isNullOrEmpty()) add("$ARG_RXCUI=${Uri.encode(rxcui)}")
            }
        return if (params.isEmpty()) NEW_MEDICATION else "$NEW_MEDICATION?${params.joinToString("&")}"
    }

    const val ARG_REMINDER_ID = "reminderId"
    const val ARG_SCHEDULED_TIME = "scheduledTime"

    /**
     * The pattern the answer destination registers. Both arguments are optional strings
     * parsed by the screen, so a link missing either lands on "Invalid reminder link"
     * rather than failing to resolve.
     */
    const val ANSWER_PATTERN = "$ANSWER_ROUTE?$ARG_REMINDER_ID={$ARG_REMINDER_ID}&$ARG_SCHEDULED_TIME={$ARG_SCHEDULED_TIME}"

    /** The route that opens the answer screen for one Occurrence: what a timeline tap and a notification tap both use. */
    fun answer(reminderId: String, scheduledTime: Long): String = answerRoute(TapTarget(reminderId, scheduledTime))

    /** The slot quick-answer destination reached when tapping a merged medication slot notification. */
    const val SLOT_PATTERN =
        "$SLOT_ROUTE?$ARG_PROFILE_ID={$ARG_PROFILE_ID}&$ARG_SCHEDULED_TIME={$ARG_SCHEDULED_TIME}&$ARG_BATCH_GROUP={$ARG_BATCH_GROUP}"

    /** Route opening the slot quick-answer screen for `(profileId, scheduledTime, batchGroup)`. */
    fun slot(profileId: String, scheduledTime: Long, batchGroup: String? = null): String {
        val normalizedProfile = com.taskrx.core.domain.normalizeProfileId(profileId)
        val normalizedGroup = batchGroup?.trim()?.ifEmpty { null }
        return buildString {
            append(SLOT_ROUTE)
            append("?$ARG_PROFILE_ID=${Uri.encode(normalizedProfile)}")
            append("&$ARG_SCHEDULED_TIME=$scheduledTime")
            if (normalizedGroup != null) append("&$ARG_BATCH_GROUP=${Uri.encode(normalizedGroup)}")
        }
    }

    /** The title resource the top bar shows for the destination whose route pattern is [route]. */
    @StringRes
    fun titleResOf(route: String?): Int =
        when (route) {
            ADD -> R.string.nav_title_add
            NEW_TASK, NEW_TASK_PATTERN -> R.string.nav_title_new_task
            NEW_MEDICATION, NEW_MEDICATION_PATTERN -> R.string.nav_title_new_medication
            ADD_DOSE -> R.string.nav_title_add_dose
            BACKLOG -> R.string.nav_title_backlog
            HISTORY -> R.string.nav_title_history
            CATCH_UP -> R.string.nav_title_catch_up
            REMINDERS -> R.string.nav_title_reminders
            ADHERENCE -> R.string.nav_title_adherence
            SUPPLIES -> R.string.nav_title_supplies
            DRUG_SEARCH -> R.string.nav_title_drug_search
            BARCODE_SCAN -> R.string.nav_title_barcode_scan
            SYNC_PROBLEMS -> R.string.nav_title_sync_problems
            SETTINGS -> R.string.nav_title_settings
            NOTICES -> R.string.nav_title_notices
            SPACING_RULES -> R.string.nav_title_spacing_rules
            PLANS -> R.string.nav_title_plans
            APPOINTMENTS -> R.string.nav_title_appointments
            SHARE, SHARE_PATTERN -> R.string.nav_title_share
            EDIT_PATTERN -> R.string.nav_title_edit
            ANSWER_PATTERN -> R.string.nav_title_answer
            SLOT_PATTERN -> R.string.nav_title_slot
            else -> R.string.nav_title_app
        }
}
