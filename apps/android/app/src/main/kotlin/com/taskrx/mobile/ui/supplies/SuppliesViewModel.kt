package com.taskrx.mobile.ui.supplies

import android.util.Log
import androidx.annotation.StringRes
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.taskrx.core.domain.Reminder
import com.taskrx.core.refill.RefillProjection
import com.taskrx.core.refill.SupplyNeed
import com.taskrx.core.refill.projectSupplyNeeded
import com.taskrx.core.refill.supplyAfterRefill
import com.taskrx.core.time.atClockTimeOnDayOf
import com.taskrx.mobile.AppContainer
import com.taskrx.mobile.R
import com.taskrx.mobile.data.Change
import com.taskrx.mobile.data.UpdateReminderPatch
import com.taskrx.mobile.dose.RecordResult
import com.taskrx.mobile.format.formatSupplyCount
import com.taskrx.mobile.refill.RefillRow
import com.taskrx.mobile.ui.components.ToastKind
import com.taskrx.mobile.ui.components.ToastRequest
import java.time.Instant
import java.time.ZoneId
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

/** What the list is ordered by. Each puts the medication to look at first on top; "not recorded" is always last. */
enum class SupplySort(val label: String, @StringRes val labelRes: Int) {
    Name("Name", R.string.supplies_sort_name),
    PillsLeft("Pills left", R.string.supplies_sort_pills_left),
    DaysLeft("Days left", R.string.supplies_sort_days_left),
}

/** Whether the inline panel on a medication row is adding a refill or editing raw supply settings. */
enum class SupplyEditMode(val label: String, @StringRes val labelRes: Int) {
    Refill("Refill", R.string.supplies_edit_mode_refill),
    Details("Supply details", R.string.supplies_edit_mode_details),
}

data class SuppliesState(
    val rows: List<RefillRow> = emptyList(),
    val sort: SupplySort = SupplySort.Name,
    /** Names of the Refill Reminders the last read added to the Backlog. */
    val raised: List<String> = emptyList(),
    /** Names of the Refill Reminders the last read withdrew. */
    val retired: List<String> = emptyList(),
    /** The medication whose supply is being edited, if any. */
    val editingId: String? = null,
    val editMode: SupplyEditMode = SupplyEditMode.Refill,
    val packingOpen: Boolean = false,
    val packingDaysText: String = "7",
    val packingNeeds: List<SupplyNeed> = emptyList(),
    val loading: Boolean = true,
    val refreshing: Boolean = false,
    val error: String? = null,
) {
    /** Validated travel/planning horizon in days, or null when blank/invalid. */
    val packingDays: Int?
        get() = packingDaysText.trim().toIntOrNull()?.takeIf { it in 1..3650 }
    /** [rows] in the order of [sort]. Ties fall back to the name, so the order never shuffles between reads. */
    val sortedRows: List<RefillRow>
        get() {
            val byName = compareBy<RefillRow, String>(String.CASE_INSENSITIVE_ORDER) { it.medication.name }
            val key: (RefillRow) -> Double? =
                when (sort) {
                    SupplySort.Name -> return rows.sortedWith(byName)
                    SupplySort.PillsLeft -> { row -> row.medication.pillsRemaining }
                    SupplySort.DaysLeft -> { row -> (row.projection as? RefillProjection.RefillOutlook)?.daysRemaining?.toDouble() }
                }
            return rows.sortedWith(compareBy<RefillRow> { key(it) == null }.thenBy { key(it) }.then(byName))
        }
}

/** The three numbers a supply is projected from. Null is "not recorded", which is not zero. */
data class SupplyDraft(
    val pillsRemaining: Double?,
    val pillsPerDose: Double?,
    val refillReminderDays: Int?,
)

/**
 * "Am I about to run out?" Mirrors archive/expo-rn:apps/mobile/app/(app)/refill.tsx.
 *
 * Every rule is :core's: `projectRefill` says how long a supply lasts, `planRefill` what a
 * Refill Reminder is, `reconcileRefills` which ones the Backlog gains and loses.
 * [com.taskrx.mobile.refill.RefillReader] runs that pass BEFORE this has anything to show,
 * so opening the screen is what raises and withdraws them, and no second surface can forget.
 * What the pass did is said out loud: a Reminder that appears or vanishes with no account
 * of why is the app acting behind somebody's back.
 */
class SuppliesViewModel(
    private val app: AppContainer,
    private val zone: () -> ZoneId = { ZoneId.systemDefault() },
    private val toast: (ToastRequest) -> Unit = app.toaster::show,
    private val log: (String, Throwable) -> Unit = { what, e -> Log.e("supplies", what, e) },
) : ViewModel() {
    private val mutable = MutableStateFlow(SuppliesState())
    val state: StateFlow<SuppliesState> = mutable

    private val loads = Mutex()

    /** Called on every resume: the count it comes back to would otherwise be the one from before the pharmacy. */
    fun refresh(pulled: Boolean = false): Job =
        viewModelScope.launch {
            if (pulled) mutable.update { it.copy(refreshing = true) }
            loads.withLock { load() }
        }

    private suspend fun load() {
        val userId = app.session.userId
        try {
            val reading = app.refills.read(userId, app.clock(), app.activeProfileId.value)
            // No reschedule after the raise or withdrawal: a Refill Reminder has no Schedule, so
            // it never produces an Occurrence and arming cannot change.
            mutable.update {
                it.copy(
                    rows = reading.rows,
                    raised = reading.raised,
                    retired = reading.retired,
                    packingNeeds = calculatePackingNeeds(reading.rows, it.packingOpen, it.packingDays),
                    error = null,
                )
            }
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            mutable.update { it.copy(error = e.message ?: app.appContext.getString(R.string.supplies_error_unknown)) }
        } finally {
            mutable.update { it.copy(loading = false, refreshing = false) }
        }
    }

    fun sortBy(sort: SupplySort) = mutable.update { it.copy(sort = sort) }

    fun togglePacking() =
        mutable.update { current ->
            val open = !current.packingOpen
            current.copy(
                packingOpen = open,
                packingNeeds = calculatePackingNeeds(current.rows, open, current.packingDays),
            )
        }

    fun setPackingDays(daysText: String) =
        mutable.update { current ->
            val updated = current.copy(packingDaysText = daysText)
            updated.copy(packingNeeds = calculatePackingNeeds(updated.rows, updated.packingOpen, updated.packingDays))
        }

    private fun calculatePackingNeeds(rows: List<RefillRow>, open: Boolean, days: Int?): List<SupplyNeed> {
        if (!open || days == null) return emptyList()
        val fromMs = app.clock()
        val toMs =
            Instant.ofEpochMilli(fromMs)
                .atZone(zone())
                .plusDays(days.toLong())
                .toInstant()
                .toEpochMilli() - 1L
        return projectSupplyNeeded(rows.map { it.medication }, fromMs, toMs, zone().id)
    }

    fun edit(medicationId: String, mode: SupplyEditMode = SupplyEditMode.Refill) =
        mutable.update { it.copy(editingId = medicationId, editMode = mode) }

    fun setEditMode(mode: SupplyEditMode) = mutable.update { it.copy(editMode = mode) }

    fun cancelEdit() = mutable.update { it.copy(editingId = null) }

    /**
     * Adds [added] pills/units onto the medication's freshest stored `pillsRemaining`, emitting
     * only a `SupplySet` event and keeping dose size and warning window unchanged.
     */
    fun collectRefill(medicationId: String, added: Double): Job =
        viewModelScope.launch {
            if (!added.isFinite() || added <= 0.0) {
                toast(ToastRequest(app.appContext.getString(R.string.supplies_toast_amount_positive), ToastKind.Error))
                return@launch
            }
            mutable.update { it.copy(editingId = null) }
            try {
                val medication = app.reminders.get(medicationId)
                if (medication == null) {
                    toast(ToastRequest(app.appContext.getString(R.string.supplies_toast_medication_not_found), ToastKind.Error))
                    return@launch
                }
                val next = supplyAfterRefill(medication.kind, medication.pillsRemaining, added)
                if (next == null) {
                    toast(ToastRequest(app.appContext.getString(R.string.supplies_toast_refill_add_failed), ToastKind.Error))
                    return@launch
                }
                app.reminders.update(
                    medicationId,
                    UpdateReminderPatch(pillsRemaining = Change.To(next)),
                )
                toast(
                    ToastRequest(
                        app.appContext.getString(
                            R.string.supplies_toast_refill_added,
                            formatSupplyCount(added),
                            formatSupplyCount(next),
                        ),
                        ToastKind.Success,
                    ),
                )
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                toast(ToastRequest(e.message ?: app.appContext.getString(R.string.supplies_toast_refill_save_failed), ToastKind.Error))
                return@launch
            }
            loads.withLock { load() }
        }

    /**
     * Every field is written, so clearing a box clears the column: "I no longer track this"
     * has to be sayable. The read that follows re-projects, and may raise or withdraw.
     *
     * Except the count when it was left as it stood. Doses are spent by the server
     * (ADR 0018), so a count this device re-sends unchanged would undo doses another device
     * recorded since it last pulled; only a number the person changed is theirs to set.
     */
    fun saveSupply(medicationId: String, draft: SupplyDraft): Job =
        viewModelScope.launch {
            mutable.update { it.copy(editingId = null) }
            try {
                val current = app.reminders.get(medicationId)?.pillsRemaining
                app.reminders.update(
                    medicationId,
                    UpdateReminderPatch(
                        pillsRemaining = if (draft.pillsRemaining == current) Change.Keep else Change.To(draft.pillsRemaining),
                        pillsPerDose = Change.To(draft.pillsPerDose),
                        refillReminderDays = Change.To(draft.refillReminderDays),
                    ),
                )
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                // A toast and not the error screen: the projection on screen is still the truth about what is stored.
                app.toaster.show(ToastRequest(e.message ?: app.appContext.getString(R.string.supplies_toast_supply_save_failed), ToastKind.Error))
                return@launch
            }
            loads.withLock { load() }
        }

    /**
     * Records [medication] as taken at [hour]:[minute] today, the same write as the Add Dose
     * screen. A time that has not happened yet is refused. The read that follows shows the
     * pills it used up, and may raise a Refill Reminder the new count calls for.
     */
    fun recordDose(medication: Reminder, hour: Int, minute: Int, unitsConsumed: Double? = null): Job =
        viewModelScope.launch {
            val now = app.clock()
            val at = atClockTimeOnDayOf(now, hour, minute, zone())
            if (at > now) {
                toast(ToastRequest(app.appContext.getString(R.string.supplies_toast_time_in_future), ToastKind.Error))
                return@launch
            }
            if (unitsConsumed != null && (!unitsConsumed.isFinite() || unitsConsumed <= 0.0)) {
                toast(ToastRequest(app.appContext.getString(R.string.supplies_toast_dose_positive), ToastKind.Error))
                return@launch
            }
            try {
                when (app.doses.record(medication, at, unitsConsumed)) {
                    RecordResult.Recorded -> toast(ToastRequest(app.appContext.getString(R.string.supplies_toast_dose_recorded), ToastKind.Success))
                    RecordResult.AlreadyRecorded ->
                        toast(ToastRequest(app.appContext.getString(R.string.supplies_toast_dose_already_recorded), ToastKind.Error))
                }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                log("recording a dose failed", e)
                toast(ToastRequest(app.appContext.getString(R.string.supplies_toast_dose_record_failed), ToastKind.Error))
                return@launch
            }
            loads.withLock { load() }
        }
}
