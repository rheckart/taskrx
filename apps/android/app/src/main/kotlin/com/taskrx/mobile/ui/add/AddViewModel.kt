package com.taskrx.mobile.ui.add

import androidx.annotation.StringRes
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.taskrx.core.domain.DEFAULT_PROFILE_ID
import com.taskrx.core.domain.Priority
import com.taskrx.core.domain.Profile
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.ScheduleTimes
import com.taskrx.core.domain.TimezonePolicy
import com.taskrx.core.domain.normalizeProfileId
import com.taskrx.core.parser.ReadPhraseOptions
import com.taskrx.core.parser.ReminderDraft
import com.taskrx.core.parser.isSavableDraft
import com.taskrx.core.parser.readPhrase
import com.taskrx.core.parser.withKind
import com.taskrx.core.parser.withName
import com.taskrx.core.schedule.isValidTimezone
import com.taskrx.core.template.Template
import com.taskrx.core.template.templateToDraft
import com.taskrx.core.template.templateToReminderDraft
import com.taskrx.mobile.AppContainer
import com.taskrx.mobile.R
import com.taskrx.mobile.data.CreateReminderInput
import com.taskrx.mobile.ui.components.ToastKind
import com.taskrx.mobile.ui.components.ToastRequest
import java.time.ZoneId
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

/** Resource IDs for everything that differs between the two Kinds. */
data class KindCopyRes(
    @StringRes val namePlaceholderRes: Int,
    @StringRes val notesLabelRes: Int,
    @StringRes val notesPlaceholderRes: Int,
    @StringRes val saveButtonRes: Int,
    @StringRes val savedToastRes: Int,
)

fun copyResFor(kind: ReminderKind): KindCopyRes =
    when (kind) {
        ReminderKind.Medication ->
            KindCopyRes(
                namePlaceholderRes = R.string.add_med_name_placeholder,
                notesLabelRes = R.string.add_med_notes_label,
                notesPlaceholderRes = R.string.add_med_notes_placeholder,
                saveButtonRes = R.string.add_med_save_button,
                savedToastRes = R.string.add_med_saved_toast,
            )
        ReminderKind.Task ->
            KindCopyRes(
                namePlaceholderRes = R.string.add_task_name_placeholder,
                notesLabelRes = R.string.add_task_notes_label,
                notesPlaceholderRes = R.string.add_task_notes_placeholder,
                saveButtonRes = R.string.add_task_save_button,
                savedToastRes = R.string.add_task_saved_toast,
            )
    }

/** Everything that differs between the two Kinds, said once: a Kind is a column in a table, not a branch. */
data class KindCopy(
    val namePlaceholder: String,
    val notesLabel: String,
    val notesPlaceholder: String,
    val saveButton: String,
    val savedToast: String,
)

fun copyFor(kind: ReminderKind): KindCopy =
    when (kind) {
        ReminderKind.Medication ->
            KindCopy(
                namePlaceholder = "e.g. Metformin",
                notesLabel = "Instructions",
                notesPlaceholder = "e.g. with food",
                saveButton = "Save medication",
                savedToast = "Medication added",
            )
        ReminderKind.Task ->
            KindCopy(
                namePlaceholder = "e.g. Call the pharmacy",
                notesLabel = "Notes",
                notesPlaceholder = "e.g. ask about the repeat",
                saveButton = "Save task",
                savedToast = "Task added",
            )
    }

val EXAMPLE_PHRASE_RES: List<Int> =
    listOf(
        R.string.add_example_phrase_1,
        R.string.add_example_phrase_2,
        R.string.add_example_phrase_3,
    )

/**
 * The words the parser itself recognises, so the button says back what you could have
 * typed: "urgent" reads as Critical, "important" as High, and a chip reading "Critical"
 * would show someone who typed "urgent" a word they did not use.
 */
@StringRes
fun priorityLabelRes(priority: Priority): Int =
    when (priority) {
        Priority.Critical -> R.string.add_priority_urgent
        Priority.High -> R.string.add_priority_important
        Priority.Normal -> R.string.add_priority_normal
        Priority.Low -> R.string.add_priority_low
    }

fun priorityLabel(priority: Priority): String =
    when (priority) {
        Priority.Critical -> "Urgent"
        Priority.High -> "Important"
        Priority.Normal -> "Normal"
        Priority.Low -> "Low"
    }

/** Whether the phrase named any part of the supply picture. */
fun namesSupply(draft: ReminderDraft): Boolean =
    draft.pillsRemaining != null || draft.pillsPerDose != null || draft.refillReminderDays != null

data class AddState(
    val phrase: String = "",
    /** Null while the person is still typing the phrase. */
    val draft: ReminderDraft? = null,
    /** Whether [draft] is what the parser read, or the blank one it fell back to. */
    val understood: Boolean = false,
    /** Whether the current phrase came from voice input rather than typing. */
    val fromVoice: Boolean = false,
    /** Shown on the phrase step when voice input is unavailable or returned no speech. */
    val voiceMessage: String? = null,
    /**
     * Whether to offer the supply boxes for a medication the phrase said nothing about.
     * A count the parser missed is as misread as one it got wrong, so there has to be a
     * way to it; a form that opens with three empty boxes is a different screen.
     */
    val supplyOpen: Boolean = false,
    val saving: Boolean = false,
    /** Written; the screen leaves. Stays set so a second tap cannot write a second row on the way out. */
    val saved: Boolean = false,
    val error: String? = null,
    val profileId: String = DEFAULT_PROFILE_ID,
    val profiles: List<Profile> = emptyList(),
    val useFixedTimezone: Boolean = false,
    val fixedZoneId: String = ZoneId.systemDefault().id,
    val templates: List<Template> = emptyList(),
    val selectedTemplateName: String? = null,
    val tags: List<String> = emptyList(),
) {
    val timezonePolicy: TimezonePolicy
        get() = if (useFixedTimezone) TimezonePolicy.FixedZone(fixedZoneId.trim()) else TimezonePolicy.FollowLocalClock

    val timezoneValid: Boolean
        get() = !useFixedTimezone || isValidTimezone(fixedZoneId.trim())

    val canRead: Boolean get() = phrase.trim().isNotEmpty()
    val canSave: Boolean get() = draft != null && isSavableDraft(draft) && timezoneValid && !saving && !saved
}

/**
 * Type a phrase, get the right Reminder. Mirrors archive/expo-rn:apps/mobile/app/(app)/add.tsx.
 *
 * The engine is :core's `readPhrase`; this adds no grammar. It collects a phrase, hands
 * it over, holds what came back as an editable draft, and writes what the person agreed
 * to. Every rule it appears to apply (which Kind a phrase is, what a failed read falls
 * back to, what a Kind correction may not carry across, whether a draft can be saved) is
 * a :core function with a case pinning it.
 *
 * Nothing is saved until it has been seen, and it never dead-ends: `readPhrase` returns a
 * draft even for the inputs the parser refuses, so "I could not read that" is a message
 * above a form that is already open. It works with no signal; the parse is pure.
 */
class AddViewModel(
    private val app: AppContainer,
) : ViewModel() {
    private var lastDefaultProfileId = app.activeProfileId.value
    private val mutable = MutableStateFlow(AddState(profileId = lastDefaultProfileId))
    val state: StateFlow<AddState> = mutable

    init {
        refreshProfiles()
        refreshTemplates()
    }

    fun refreshTemplates(): Job =
        viewModelScope.launch {
            val loaded = runCatching { app.templates.list(app.session.userId) }.getOrDefault(emptyList())
            mutable.update { it.copy(templates = loaded) }
        }

    fun applyTemplate(template: Template) {
        val templateDraft = templateToDraft(template)
        val reminderDraft = templateToReminderDraft(template)
        val policy = templateDraft.timezonePolicy
        mutable.update {
            it.copy(
                phrase = templateDraft.name,
                draft = reminderDraft,
                understood = true,
                fromVoice = false,
                voiceMessage = null,
                selectedTemplateName = template.name,
                tags = templateDraft.tags,
                useFixedTimezone = policy is TimezonePolicy.FixedZone,
                fixedZoneId = (policy as? TimezonePolicy.FixedZone)?.zoneId ?: it.fixedZoneId,
                supplyOpen = namesSupply(reminderDraft),
                error = null,
            )
        }
    }

    fun deleteTemplate(template: Template): Job =
        viewModelScope.launch {
            try {
                app.templates.delete(template.id)
                val remaining = runCatching { app.templates.list(app.session.userId) }.getOrDefault(emptyList())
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

    fun setPhrase(phrase: String) =
        mutable.update { it.copy(phrase = phrase, fromVoice = false, voiceMessage = null, selectedTemplateName = null, tags = emptyList()) }

    fun usePhrase(example: String) = setPhrase(example)

    /**
     * Feeds a speech recognizer transcript straight into `:core`'s parser so the person sees
     * the parsed preview and confirms before anything is saved.
     */
    fun applyVoiceTranscript(transcript: String?) {
        val trimmed = transcript?.trim().orEmpty()
        if (trimmed.isEmpty()) {
            mutable.update { it.copy(voiceMessage = app.appContext.getString(R.string.add_voice_no_speech)) }
            return
        }
        val reading = readPhrase(trimmed, ReadPhraseOptions(now = app.clock()))
        mutable.update {
            it.copy(
                phrase = trimmed,
                draft = reading.draft,
                understood = reading.understood,
                fromVoice = true,
                voiceMessage = null,
                selectedTemplateName = null,
                tags = emptyList(),
                supplyOpen = namesSupply(reading.draft),
                error = null,
            )
        }
    }

    /** Shown when the device has no speech recognizer activity installed. */
    fun onVoiceUnavailable() {
        mutable.update {
            it.copy(voiceMessage = app.appContext.getString(R.string.add_voice_unavailable))
        }
    }

    /**
     * The clock is read per press, and that is right rather than one captured with the
     * phrase: it anchors an `every N hours` schedule, which means "starting now".
     */
    fun read() {
        val reading = readPhrase(mutable.value.phrase, ReadPhraseOptions(now = app.clock()))
        mutable.update {
            it.copy(
                draft = reading.draft,
                understood = reading.understood,
                voiceMessage = null,
                selectedTemplateName = null,
                tags = emptyList(),
                supplyOpen = namesSupply(reading.draft),
                error = null,
            )
        }
    }

    /** Back to the phrase, with the phrase still in the box. */
    fun editPhrase() = mutable.update { it.copy(draft = null, selectedTemplateName = null) }

    private fun patch(change: (ReminderDraft) -> ReminderDraft) =
        mutable.update { state -> state.draft?.let { state.copy(draft = change(it)) } ?: state }

    /** What a task may not carry is `withKind`'s to drop; closing the supply panel is presentation. */
    fun setKind(kind: ReminderKind) {
        patch { withKind(it, kind) }
        if (kind == ReminderKind.Task) mutable.update { it.copy(supplyOpen = false) }
    }

    /** Through `withName`, so typing over a name picked from RxNorm takes the concept id with it. */
    fun setName(name: String) = patch { withName(it, name) }

    fun setDosage(text: String) = patch { it.copy(dosage = text.takeUnless { t -> t.isBlank() }) }

    fun setInstructions(text: String) = patch { it.copy(instructions = text.takeUnless { t -> t.isBlank() }) }

    fun setPriority(priority: Priority) = patch { it.copy(priority = priority) }

    fun setSchedule(schedule: ScheduleTimes) = patch { it.copy(schedule = schedule) }

    fun setUseFixedTimezone(fixed: Boolean) = mutable.update { it.copy(useFixedTimezone = fixed) }

    fun setFixedZoneId(zoneId: String) = mutable.update { it.copy(fixedZoneId = zoneId) }

    fun setPillsRemaining(value: Double?) = patch { it.copy(pillsRemaining = value) }

    fun setPillsPerDose(value: Double?) = patch { it.copy(pillsPerDose = value) }

    fun setRefillReminderDays(value: Int?) = patch { it.copy(refillReminderDays = value) }

    fun openSupply() = mutable.update { it.copy(supplyOpen = true) }

    fun save(): Job =
        viewModelScope.launch {
            val current = mutable.value
            val draft = current.draft ?: return@launch
            if (current.saving || current.saved || !isSavableDraft(draft) || !current.timezoneValid) return@launch
            mutable.update { it.copy(saving = true, error = null) }
            try {
                val userId = app.session.userId
                // Trimmed at the boundary rather than on every keystroke, so a space
                // typed between two words is not eaten as it is typed.
                app.reminders.create(
                    CreateReminderInput(
                        userId = userId,
                        kind = draft.kind,
                        name = draft.name.trim(),
                        schedule = draft.schedule,
                        priority = draft.priority,
                        rxcui = draft.rxcui,
                        dosage = draft.dosage?.trim(),
                        instructions = draft.instructions?.trim(),
                        tags = current.tags.takeIf { it.isNotEmpty() },
                        pillsRemaining = draft.pillsRemaining,
                        pillsPerDose = draft.pillsPerDose,
                        refillReminderDays = draft.refillReminderDays,
                        profileId = current.profileId,
                        timezonePolicy = current.timezonePolicy,
                    ),
                )
                app.notifications.rescheduleAfterWrite(userId)
                app.toaster.show(ToastRequest(app.appContext.getString(copyResFor(draft.kind).savedToastRes), ToastKind.Success))
                mutable.update { it.copy(saving = false, saved = true) }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                mutable.update { it.copy(saving = false, error = e.message ?: app.appContext.getString(R.string.common_save_failed)) }
                app.toaster.show(ToastRequest(app.appContext.getString(R.string.common_could_not_save_retry), ToastKind.Error))
            }
        }
}
