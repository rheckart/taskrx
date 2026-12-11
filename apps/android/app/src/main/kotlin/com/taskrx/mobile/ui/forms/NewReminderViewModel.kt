package com.taskrx.mobile.ui.forms

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.taskrx.core.domain.DEFAULT_PROFILE_ID
import com.taskrx.core.domain.Profile
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.ScheduleTimes
import com.taskrx.core.domain.TimezonePolicy
import com.taskrx.core.domain.isWellFormedSchedule
import com.taskrx.core.domain.normalizeProfileId
import com.taskrx.core.domain.onceTimes
import com.taskrx.core.schedule.isValidTimezone
import com.taskrx.core.template.Template
import com.taskrx.core.template.templateToDraft
import com.taskrx.mobile.AppContainer
import com.taskrx.mobile.R
import com.taskrx.mobile.data.CreateReminderInput
import com.taskrx.mobile.ui.add.copyResFor
import com.taskrx.mobile.ui.components.ToastKind
import com.taskrx.mobile.ui.components.ToastRequest
import java.time.ZoneId
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

data class NewReminderState(
    val kind: ReminderKind,
    val name: String = "",
    /** The medication form's optional dosage. */
    val dosage: String = "",
    /** The task form's optional notes. */
    val notes: String = "",
    /** Optional medication instructions carried from a template. */
    val instructions: String = "",
    val schedule: ScheduleTimes,
    val saving: Boolean = false,
    /** Written; the screen leaves. Stays set so a second tap cannot write a second row on the way out. */
    val saved: Boolean = false,
    val error: String? = null,
    val profileId: String = DEFAULT_PROFILE_ID,
    val profiles: List<Profile> = emptyList(),
    val useFixedTimezone: Boolean = false,
    val fixedZoneId: String = ZoneId.systemDefault().id,
    val rxcui: String? = null,
    val tags: List<String> = emptyList(),
    val pillsPerDose: Double? = null,
    val refillReminderDays: Int? = null,
    val templates: List<Template> = emptyList(),
) {
    val timezonePolicy: TimezonePolicy
        get() = if (useFixedTimezone) TimezonePolicy.FixedZone(fixedZoneId.trim()) else TimezonePolicy.FollowLocalClock

    val timezoneValid: Boolean
        get() = !useFixedTimezone || isValidTimezone(fixedZoneId.trim())

    val canSave: Boolean
        get() = name.trim().isNotEmpty() && isWellFormedSchedule(schedule) && timezoneValid && !saving && !saved
}

/**
 * The hand-entry forms for a medication and for a task. Mirrors archive/expo-rn:apps/mobile
 * `meds/new.tsx` and `tasks/new.tsx`.
 *
 * One class for two screens, with the Kind as a parameter, because the forms differ in
 * which optional field they offer and in their defaults, and in nothing else: a task has
 * no dosage, no RxCUI, no pill count and no refill threshold, and those are absent rather
 * than disabled. What the two share, the Schedule, is the picker.
 *
 * The default is `once` for a task (a one-off far more often than a medication is) and
 * `daily` for a medication, which is the common case for each.
 */
class NewReminderViewModel(
    private val app: AppContainer,
    kind: ReminderKind,
    /** A name already chosen, from a drug-search pick or shared text; empty for a blank form. */
    initialName: String = "",
    /** The RxNorm concept the name was picked from, stored with the Reminder. Medications only. */
    rxcui: String? = null,
    /** Optional task notes pre-filled from shared or highlighted text. Tasks only. */
    initialNotes: String = "",
    /** Optional suggested moment read from shared or highlighted text. Tasks only. */
    initialAt: Long? = null,
    /** Optional medication dosage pre-filled from a barcode scan. Medications only. */
    initialDosage: String = "",
) : ViewModel() {
    private var lastDefaultProfileId = app.activeProfileId.value
    private val mutable =
        MutableStateFlow(
            NewReminderState(
                kind = kind,
                name = initialName,
                dosage = if (kind == ReminderKind.Medication) initialDosage else "",
                notes = if (kind == ReminderKind.Task) initialNotes else "",
                rxcui = if (kind == ReminderKind.Medication) rxcui else null,
                schedule =
                    if (kind == ReminderKind.Task && initialAt != null) {
                        onceTimes(initialAt)
                    } else {
                        defaultSchedule(if (kind == ReminderKind.Task) ScheduleType.Once else ScheduleType.Daily, app.clock())
                    },
                profileId = lastDefaultProfileId,
            ),
        )
    val state: StateFlow<NewReminderState> = mutable

    init {
        refreshProfiles()
        refreshTemplates()
    }

    fun refreshTemplates(): Job =
        viewModelScope.launch {
            val loaded = runCatching { app.templates.list(app.session.userId, mutable.value.kind) }.getOrDefault(emptyList())
            mutable.update { it.copy(templates = loaded) }
        }

    fun applyScanPrefill(name: String, dosage: String? = null, rxcui: String? = null) {
        mutable.update { current ->
            if (current.kind != ReminderKind.Medication) return@update current
            current.copy(
                name = name.trim().ifEmpty { current.name },
                dosage = dosage?.trim()?.ifEmpty { null } ?: current.dosage,
                rxcui = rxcui?.trim()?.ifEmpty { null },
            )
        }
    }

    fun applyTemplate(template: Template) {
        val draft = templateToDraft(template)
        val policy = draft.timezonePolicy
        mutable.update { current ->
            val isMed = current.kind == ReminderKind.Medication
            current.copy(
                name = draft.name,
                dosage = if (isMed) draft.dosage.orEmpty() else "",
                notes = if (!isMed) draft.instructions.orEmpty() else "",
                instructions = if (isMed) draft.instructions.orEmpty() else "",
                schedule = draft.schedule,
                useFixedTimezone = policy is TimezonePolicy.FixedZone,
                fixedZoneId = (policy as? TimezonePolicy.FixedZone)?.zoneId ?: current.fixedZoneId,
                tags = draft.tags,
                pillsPerDose = if (isMed) draft.pillsPerDose else null,
                refillReminderDays = if (isMed) draft.refillReminderDays else null,
                rxcui = if (isMed) draft.rxcui else null,
            )
        }
    }

    fun deleteTemplate(template: Template): Job =
        viewModelScope.launch {
            try {
                app.templates.delete(template.id)
                val remaining = runCatching { app.templates.list(app.session.userId, mutable.value.kind) }.getOrDefault(emptyList())
                mutable.update { it.copy(templates = remaining) }
                app.toaster.show(ToastRequest(app.appContext.getString(R.string.common_removed_template, template.name), ToastKind.Success))
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                app.toaster.show(ToastRequest(e.message ?: app.appContext.getString(R.string.common_could_not_remove_template), ToastKind.Error))
            }
        }

    fun refreshProfiles(activeProfileId: String = app.activeProfileId.value): Job =
        viewModelScope.launch {
            val profiles = runCatching { app.activeProfiles(app.session.userId) }.getOrDefault(emptyList())
            val normalized = normalizeProfileId(activeProfileId)
            val resetDefault = normalized != lastDefaultProfileId
            lastDefaultProfileId = normalized
            mutable.update { current ->
                val resolvedId =
                    when {
                        resetDefault -> normalized
                        profiles.isEmpty() || profiles.any { it.id == current.profileId } -> current.profileId
                        else -> normalized
                    }
                current.copy(profiles = profiles, profileId = resolvedId)
            }
        }

    fun setProfileId(profileId: String) = mutable.update { it.copy(profileId = normalizeProfileId(profileId)) }

    fun setName(name: String) = mutable.update { it.copy(name = name) }

    fun setDosage(dosage: String) = mutable.update { it.copy(dosage = dosage) }

    fun setNotes(notes: String) = mutable.update { it.copy(notes = notes) }

    fun setSchedule(schedule: ScheduleTimes) = mutable.update { it.copy(schedule = schedule) }

    fun setUseFixedTimezone(fixed: Boolean) = mutable.update { it.copy(useFixedTimezone = fixed) }

    fun setFixedZoneId(zoneId: String) = mutable.update { it.copy(fixedZoneId = zoneId) }

    fun save(): Job =
        viewModelScope.launch {
            val current = mutable.value
            if (!current.canSave) return@launch
            mutable.update { it.copy(saving = true, error = null) }
            try {
                val userId = app.session.userId
                val dosage = current.dosage.trim().ifEmpty { null }
                val notes = current.notes.trim().ifEmpty { null }
                val medInstructions = current.instructions.trim().ifEmpty { null }
                app.reminders.create(
                    CreateReminderInput(
                        userId = userId,
                        kind = current.kind,
                        name = current.name.trim(),
                        rxcui = if (current.kind == ReminderKind.Medication) current.rxcui else null,
                        schedule = current.schedule,
                        dosage = if (current.kind == ReminderKind.Medication) dosage else null,
                        instructions = if (current.kind == ReminderKind.Task) notes else medInstructions,
                        tags = current.tags.takeIf { it.isNotEmpty() },
                        pillsPerDose = if (current.kind == ReminderKind.Medication) current.pillsPerDose else null,
                        refillReminderDays = if (current.kind == ReminderKind.Medication) current.refillReminderDays else null,
                        profileId = current.profileId,
                        timezonePolicy = current.timezonePolicy,
                    ),
                )
                app.notifications.rescheduleAfterWrite(userId)
                app.toaster.show(ToastRequest(app.appContext.getString(copyResFor(current.kind).savedToastRes), ToastKind.Success))
                mutable.update { it.copy(saving = false, saved = true) }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                mutable.update { it.copy(saving = false, error = e.message ?: app.appContext.getString(R.string.common_save_failed)) }
                app.toaster.show(ToastRequest(app.appContext.getString(R.string.common_could_not_save_retry), ToastKind.Error))
            }
        }
}
