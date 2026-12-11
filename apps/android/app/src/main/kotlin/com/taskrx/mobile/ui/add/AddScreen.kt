package com.taskrx.mobile.ui.add

import android.app.Activity
import android.content.ActivityNotFoundException
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.taskrx.core.domain.Priority
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.parser.ReminderDraft
import com.taskrx.mobile.R
import com.taskrx.mobile.format.describeSchedule
import com.taskrx.mobile.ui.TaskRxColors
import com.taskrx.mobile.ui.components.ChoiceRow
import com.taskrx.mobile.ui.components.ErrorText
import com.taskrx.mobile.ui.components.FieldLabel
import com.taskrx.mobile.ui.components.HintText
import com.taskrx.mobile.ui.components.NumberField
import com.taskrx.mobile.ui.components.PrimaryButton
import com.taskrx.mobile.ui.forms.SchedulePicker
import com.taskrx.mobile.ui.forms.ScheduleTypeChooser
import com.taskrx.mobile.ui.forms.TemplatePickerRow
import com.taskrx.mobile.ui.forms.TimezonePolicyPicker
import com.taskrx.mobile.ui.forms.scheduleTypeOf

private val KIND_RES = listOf(ReminderKind.Medication to R.string.add_kind_medication, ReminderKind.Task to R.string.add_kind_task)

/**
 * Add by phrase. Mirrors archive/expo-rn:apps/mobile/app/(app)/add.tsx.
 *
 * Nothing is saved until it has been seen: the parser is a small deterministic grammar,
 * so it is confidently wrong on phrases it does not cover, and a medication saved with a
 * misread dose is not a cosmetic failure. The draft is shown as a form and every field the
 * parser filled in is the field you correct, in place.
 *
 * The RxNorm lookup the Expo screen offered is absent: it needs the server's search action,
 * which arrives with sync (spec phase 5).
 */
@Composable
fun AddContent(
    state: AddState,
    vm: AddViewModel,
    modifier: Modifier = Modifier,
    now: () -> Long = System::currentTimeMillis,
    voiceAvailable: Boolean? = null,
    onLaunchVoice: (() -> Unit)? = null,
    onScanBarcode: (() -> Unit)? = null,
) {
    val context = LocalContext.current
    val speechAvailable = voiceAvailable ?: remember(context) { VoiceIntake.isAvailable(context) }
    val speechLauncher =
        rememberLauncherForActivityResult(ActivityResultContracts.StartActivityForResult()) { result ->
            if (result.resultCode == Activity.RESULT_OK) {
                vm.applyVoiceTranscript(VoiceIntake.extractTranscript(result.resultCode, result.data))
            }
        }
    val voicePrompt = stringResource(R.string.add_voice_prompt)
    val launchVoice: () -> Unit =
        onLaunchVoice
            ?: {
                if (!speechAvailable) {
                    vm.onVoiceUnavailable()
                } else {
                    try {
                        speechLauncher.launch(VoiceIntake.buildRecognizerIntent(voicePrompt))
                    } catch (_: ActivityNotFoundException) {
                        vm.onVoiceUnavailable()
                    }
                }
            }
    val draft = state.draft
    Column(modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(16.dp)) {
        if (draft == null) {
            PhraseStep(state, vm, speechAvailable, launchVoice, onScanBarcode)
        } else {
            DraftStep(state, draft, vm, now)
        }
    }
}

@Composable
private fun PhraseStep(
    state: AddState,
    vm: AddViewModel,
    speechAvailable: Boolean,
    onLaunchVoice: () -> Unit,
    onScanBarcode: (() -> Unit)?,
) {
    TemplatePickerRow(
        templates = state.templates,
        onApply = vm::applyTemplate,
        onDelete = vm::deleteTemplate,
        modifier = Modifier.padding(bottom = 8.dp),
    )
    val voiceInputCd = stringResource(R.string.add_voice_input_cd)
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        FieldLabel(stringResource(R.string.add_phrase_label), Modifier.weight(1f).padding(top = 0.dp))
        if (onScanBarcode != null) {
            TextButton(
                onClick = onScanBarcode,
                modifier = Modifier.testTag("add_scan_barcode_button"),
            ) {
                Text(stringResource(R.string.common_scan_barcode))
            }
        }
        TextButton(
            onClick = onLaunchVoice,
            enabled = speechAvailable,
            modifier =
                Modifier
                    .testTag("voice_input_button")
                    .semantics { contentDescription = voiceInputCd },
        ) {
            Text(stringResource(R.string.add_speak))
        }
    }
    OutlinedTextField(
        value = state.phrase,
        onValueChange = vm::setPhrase,
        modifier = Modifier.fillMaxWidth().padding(top = 4.dp).heightIn(min = 88.dp),
        placeholder = { Text(stringResource(R.string.add_phrase_placeholder)) },
        keyboardOptions = androidx.compose.foundation.text.KeyboardOptions(capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false),
    )
    state.voiceMessage?.let { ErrorText(it) }
    HintText(
        stringResource(
            if (speechAvailable) R.string.add_phrase_hint_voice_available else R.string.add_phrase_hint_voice_unavailable,
        ),
    )

    Column(Modifier.padding(top = 16.dp)) {
        for (exampleRes in EXAMPLE_PHRASE_RES) {
            val example = stringResource(exampleRes)
            val exampleCd = stringResource(R.string.add_example_cd, example)
            TextButton(
                onClick = { vm.usePhrase(example) },
                modifier = Modifier.semantics { contentDescription = exampleCd },
            ) { Text(example) }
        }
    }

    PrimaryButton(stringResource(R.string.add_review_button), vm::read, Modifier.padding(top = 24.dp), enabled = state.canRead)
}

@Composable
private fun DraftStep(state: AddState, draft: ReminderDraft, vm: AddViewModel, now: () -> Long) {
    val isMedication = draft.kind == ReminderKind.Medication
    val copy = copyResFor(draft.kind)

    Column(Modifier.fillMaxWidth().clip(RoundedCornerShape(8.dp)).background(TaskRxColors.PanelBlue).padding(12.dp)) {
        val header =
            stringResource(
                when {
                    state.selectedTemplateName != null -> R.string.add_header_from_template
                    state.fromVoice -> R.string.add_header_you_said
                    else -> R.string.add_header_you_typed
                },
            )
        Text(header, color = TaskRxColors.Secondary, fontSize = 12.sp, fontWeight = FontWeight.SemiBold)
        Text(
            state.selectedTemplateName ?: state.phrase.trim(),
            Modifier.padding(top = 4.dp, bottom = 8.dp),
            style = MaterialTheme.typography.bodyLarge,
        )
        TextButton(onClick = vm::editPhrase) {
            Text(stringResource(if (state.selectedTemplateName != null) R.string.add_choose_another else R.string.add_edit_phrase))
        }
    }

    if (state.understood) {
        HintText(stringResource(R.string.add_draft_understood_hint), Modifier.padding(top = 8.dp))
    } else {
        // Our words, not the parser's `reasons`: those tell a person how the grammar
        // failed, when the only thing they can act on is the form already open below.
        Notice(
            title = stringResource(R.string.add_draft_unparsed_title),
            body = stringResource(R.string.add_draft_unparsed_body),
            modifier = Modifier.padding(top = 16.dp),
        )
    }

    if (state.profiles.size > 1) {
        FieldLabel(stringResource(R.string.common_profile))
        ChoiceRow(state.profiles.map { it.id to it.name }, state.profileId, vm::setProfileId)
    }

    FieldLabel(stringResource(R.string.add_field_kind))
    ChoiceRow(KIND_RES.map { (kind, resId) -> kind to stringResource(resId) }, draft.kind, vm::setKind)

    FieldLabel(stringResource(R.string.add_field_name))
    OutlinedTextField(
        value = draft.name,
        onValueChange = vm::setName,
        modifier = Modifier.fillMaxWidth().padding(top = 4.dp),
        singleLine = true,
        placeholder = { Text(stringResource(copy.namePlaceholderRes)) },
    )

    if (isMedication) {
        FieldLabel(stringResource(R.string.add_field_dosage))
        OutlinedTextField(
            value = draft.dosage ?: "",
            onValueChange = vm::setDosage,
            modifier = Modifier.fillMaxWidth().padding(top = 4.dp),
            singleLine = true,
            placeholder = { Text(stringResource(R.string.add_dosage_placeholder)) },
        )
    }

    FieldLabel(stringResource(copy.notesLabelRes))
    OutlinedTextField(
        value = draft.instructions ?: "",
        onValueChange = vm::setInstructions,
        modifier = Modifier.fillMaxWidth().padding(top = 4.dp),
        singleLine = true,
        placeholder = { Text(stringResource(copy.notesPlaceholderRes)) },
    )

    FieldLabel(stringResource(R.string.add_field_priority))
    ChoiceRow(Priority.entries.map { it to stringResource(priorityLabelRes(it)) }, draft.priority, vm::setPriority)

    FieldLabel(stringResource(R.string.add_field_schedule))
    Text(describeSchedule(draft.schedule), Modifier.padding(top = 4.dp, bottom = 8.dp), style = MaterialTheme.typography.bodyLarge)
    ScheduleTypeChooser(scheduleTypeOf(draft.schedule), vm::setSchedule, now, offerAsNeeded = isMedication)
    SchedulePicker(draft.schedule, vm::setSchedule, now = now, offerDoseUnits = isMedication)

    TimezonePolicyPicker(
        useFixedTimezone = state.useFixedTimezone,
        fixedZoneId = state.fixedZoneId,
        onUseFixedTimezone = vm::setUseFixedTimezone,
        onFixedZoneId = vm::setFixedZoneId,
    )

    // Supply, for a medication. Shown outright when the phrase named any of the three,
    // because those are readings and a reading is what this screen is for putting right.
    // Behind one tap when it named none, so the parser's silence is appealable without the
    // form opening on three empty boxes.
    if (isMedication) {
        if (state.supplyOpen) {
            NumberField(stringResource(R.string.add_field_pills_remaining), draft.pillsRemaining, vm::setPillsRemaining)
            NumberField(stringResource(R.string.add_field_pills_per_dose), draft.pillsPerDose, vm::setPillsPerDose)
            NumberField(stringResource(R.string.add_field_refill_days), draft.refillReminderDays, onChange = { vm.setRefillReminderDays(it?.toInt()) })
        } else {
            TextButton(onClick = vm::openSupply, Modifier.padding(top = 8.dp)) { Text(stringResource(R.string.add_open_supply)) }
        }
    }

    // Said out loud rather than dropped. The parser never rejects a phrase, it parses
    // around what it cannot place, so without this a word with no effect looks the same as
    // one that had.
    if (draft.unparsedTokens.isNotEmpty()) {
        Notice(
            title = stringResource(R.string.add_not_used_title, draft.unparsedTokens.joinToString(", ")),
            body = stringResource(R.string.add_not_used_body),
            modifier = Modifier.padding(top = 20.dp),
        )
    }

    if (state.tags.isNotEmpty()) {
        HintText(stringResource(R.string.add_tags_hint, state.tags.joinToString(", ")), Modifier.padding(top = 8.dp))
    }

    if (draft.kind == ReminderKind.Task) {
        HintText(stringResource(R.string.add_task_delivery_note), Modifier.padding(top = 20.dp))
    }

    state.error?.let { ErrorText(stringResource(R.string.common_save_failed_fmt, it), Modifier.padding(top = 16.dp)) }

    PrimaryButton(stringResource(copy.saveButtonRes), vm::save, Modifier.padding(top = 24.dp), enabled = state.canSave, busy = state.saving)
}

@Composable
private fun Notice(title: String, body: String, modifier: Modifier = Modifier) {
    Column(
        modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(8.dp))
            .background(TaskRxColors.TaskTint)
            .padding(12.dp)
            .semantics(mergeDescendants = true) {},
    ) {
        Text(title, color = TaskRxColors.Task, fontWeight = FontWeight.Bold)
        Text(body, Modifier.padding(top = 4.dp), color = TaskRxColors.WarnText, fontSize = 13.sp)
    }
}
