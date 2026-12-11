package com.taskrx.mobile.ui.plans

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Checkbox
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import com.taskrx.core.domain.Plan
import com.taskrx.core.domain.PlanStepAction
import com.taskrx.core.plan.PlanProposal
import com.taskrx.core.plan.PlanProposedChange
import com.taskrx.mobile.R
import com.taskrx.mobile.format.describeSchedule
import com.taskrx.mobile.format.formatFullDayTime
import com.taskrx.mobile.format.planRefusalText
import com.taskrx.mobile.ui.TaskRxColors
import com.taskrx.mobile.ui.components.ChoiceRow
import com.taskrx.mobile.ui.components.EmptyState
import com.taskrx.mobile.ui.components.ErrorText
import com.taskrx.mobile.ui.components.FieldLabel
import com.taskrx.mobile.ui.components.HintText
import com.taskrx.mobile.ui.components.ListScaffold
import com.taskrx.mobile.ui.components.PrimaryButton
import com.taskrx.mobile.ui.forms.InstantField
import java.time.ZoneId

@Composable
fun PlansContent(
    state: PlansState,
    onRefresh: () -> Unit,
    onStartCreate: () -> Unit,
    onStartEdit: (Plan) -> Unit,
    onCancelEditor: () -> Unit,
    onEditorName: (String) -> Unit,
    onEditorAnchorAt: (Long) -> Unit,
    onAddStep: () -> Unit,
    onUpdateStep: (Int, (PlanStepDraft) -> PlanStepDraft) -> Unit,
    onRemoveStep: (Int) -> Unit,
    onSavePlan: () -> Unit,
    onOpenReview: (Plan) -> Unit,
    onDismissReview: () -> Unit,
    onShiftAnchorAt: (Long) -> Unit,
    onToggleProposal: (String) -> Unit,
    onApproveProposals: () -> Unit,
    onDeletePlan: (String) -> Unit,
    modifier: Modifier = Modifier,
    now: () -> Long = System::currentTimeMillis,
    zone: ZoneId = ZoneId.systemDefault(),
) {
    state.editor?.let { editor ->
        PlanEditorScreen(
            editor = editor,
            state = state,
            onName = onEditorName,
            onAnchorAt = onEditorAnchorAt,
            onAddStep = onAddStep,
            onUpdateStep = onUpdateStep,
            onRemoveStep = onRemoveStep,
            onSave = onSavePlan,
            onCancel = onCancelEditor,
            now = now,
            modifier = modifier,
        )
        return
    }

    state.review?.let { review ->
        PlanProposalReviewScreen(
            review = review,
            busy = state.busy,
            error = state.error,
            onShiftAnchorAt = onShiftAnchorAt,
            onToggleProposal = onToggleProposal,
            onApprove = onApproveProposals,
            onDismiss = onDismissReview,
            now = now,
            zone = zone,
            modifier = modifier,
        )
        return
    }

    ListScaffold(
        loading = state.loading,
        error = state.error,
        refreshing = state.refreshing,
        onRefresh = onRefresh,
        skeletonRows = 4,
        loadingDescription = stringResource(R.string.plans_loading),
        modifier = modifier,
    ) {
        item(key = "header") {
            Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp)) {
                HintText(stringResource(R.string.plans_header_hint))
                TextButton(
                    onClick = onStartCreate,
                    enabled = state.reminders.isNotEmpty(),
                    modifier = Modifier.padding(top = 4.dp).testTag("add_plan_button"),
                ) { Text(stringResource(R.string.plans_action_new)) }
            }
            HorizontalDivider(color = TaskRxColors.Divider)
        }
        if (state.plans.isEmpty()) {
            item {
                EmptyState(
                    stringResource(R.string.plans_empty_title),
                    stringResource(
                        if (state.reminders.isEmpty()) R.string.plans_empty_no_reminders else R.string.plans_empty_with_reminders,
                    ),
                    Modifier.fillParentMaxSize(),
                )
            }
        } else {
            items(state.plans, key = { it.id }) { plan ->
                PlanRow(
                    plan = plan,
                    zone = zone,
                    onReview = { onOpenReview(plan) },
                    onEdit = { onStartEdit(plan) },
                    onDelete = { onDeletePlan(plan.id) },
                )
            }
        }
    }
}

@Composable
private fun PlanRow(
    plan: Plan,
    zone: ZoneId,
    onReview: () -> Unit,
    onEdit: () -> Unit,
    onDelete: () -> Unit,
) {
    Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp)) {
        Text(plan.name, style = MaterialTheme.typography.bodyLarge, fontWeight = FontWeight.SemiBold)
        Text(
            stringResource(R.string.plans_row_anchor, formatFullDayTime(plan.anchorAt, zone)),
            Modifier.padding(top = 2.dp),
            color = TaskRxColors.BodyText,
            style = MaterialTheme.typography.bodyMedium,
        )
        Text(
            stringResource(
                if (plan.steps.size == 1) R.string.plans_step_count_one else R.string.plans_step_count_other,
                plan.steps.size,
            ),
            Modifier.padding(top = 2.dp),
            color = TaskRxColors.Secondary,
            style = MaterialTheme.typography.bodySmall,
        )
        Row(Modifier.padding(top = 6.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            OutlinedButton(onClick = onReview) { Text(stringResource(R.string.plans_action_shift_review)) }
            TextButton(onClick = onEdit) { Text(stringResource(R.string.plans_action_edit)) }
            TextButton(onClick = onDelete) { Text(stringResource(R.string.plans_action_remove), color = TaskRxColors.Error) }
        }
    }
    HorizontalDivider(color = TaskRxColors.Divider)
}

@Composable
private fun PlanEditorScreen(
    editor: PlanEditorState,
    state: PlansState,
    onName: (String) -> Unit,
    onAnchorAt: (Long) -> Unit,
    onAddStep: () -> Unit,
    onUpdateStep: (Int, (PlanStepDraft) -> PlanStepDraft) -> Unit,
    onRemoveStep: (Int) -> Unit,
    onSave: () -> Unit,
    onCancel: () -> Unit,
    now: () -> Long,
    modifier: Modifier = Modifier,
) {
    Column(modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(16.dp)) {
        Text(
            stringResource(if (editor.editingPlanId == null) R.string.plans_editor_title_new else R.string.plans_editor_title_edit),
            style = MaterialTheme.typography.titleMedium,
            fontWeight = FontWeight.SemiBold,
        )
        HintText(stringResource(R.string.plans_editor_hint))

        FieldLabel(stringResource(R.string.plans_field_name))
        OutlinedTextField(
            value = editor.name,
            onValueChange = onName,
            modifier = Modifier.fillMaxWidth().padding(top = 4.dp).testTag("plan_name_input"),
            singleLine = true,
            placeholder = { Text(stringResource(R.string.plans_field_name_placeholder)) },
        )

        InstantField(
            label = stringResource(R.string.plans_field_anchor),
            hint = stringResource(R.string.plans_field_anchor_hint),
            value = editor.anchorAt,
            onChange = onAnchorAt,
            now = now,
        )

        FieldLabel(stringResource(R.string.plans_field_steps))
        for ((index, step) in editor.steps.withIndex()) {
            Column(Modifier.fillMaxWidth().padding(top = 8.dp)) {
                Text(stringResource(R.string.plans_step_heading, index + 1), style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                ChoiceRow(
                    options = state.reminders.map { it.id to it.name },
                    value = step.reminderId,
                    onChange = { remId -> onUpdateStep(index) { it.copy(reminderId = remId) } },
                )
                ChoiceRow(
                    options =
                        listOf(
                            StepOffsetKind.MinutesFromAnchor to stringResource(R.string.plans_offset_minutes),
                            StepOffsetKind.CivilDayTime to stringResource(R.string.plans_offset_civil_day_time),
                        ),
                    value = step.offsetKind,
                    onChange = { kind -> onUpdateStep(index) { it.copy(offsetKind = kind) } },
                    modifier = Modifier.padding(top = 6.dp),
                )
                when (step.offsetKind) {
                    StepOffsetKind.MinutesFromAnchor ->
                        OutlinedTextField(
                            value = step.offsetMinutesText,
                            onValueChange = { text -> onUpdateStep(index) { it.copy(offsetMinutesText = text) } },
                            modifier = Modifier.fillMaxWidth().padding(top = 6.dp),
                            singleLine = true,
                            label = { Text(stringResource(R.string.plans_field_offset_minutes)) },
                            keyboardOptions = androidx.compose.foundation.text.KeyboardOptions(keyboardType = KeyboardType.Number),
                        )
                    StepOffsetKind.CivilDayTime -> {
                        Row(Modifier.fillMaxWidth().padding(top = 6.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            OutlinedTextField(
                                value = step.offsetDaysText,
                                onValueChange = { text -> onUpdateStep(index) { it.copy(offsetDaysText = text) } },
                                modifier = Modifier.weight(1f),
                                singleLine = true,
                                label = { Text(stringResource(R.string.plans_field_offset_days)) },
                                keyboardOptions = androidx.compose.foundation.text.KeyboardOptions(keyboardType = KeyboardType.Number),
                            )
                            OutlinedTextField(
                                value = step.timeText,
                                onValueChange = { text -> onUpdateStep(index) { it.copy(timeText = text) } },
                                modifier = Modifier.weight(1f),
                                singleLine = true,
                                label = { Text(stringResource(R.string.plans_field_offset_time)) },
                            )
                        }
                    }
                }
                ChoiceRow(
                    options =
                        listOf(
                            PlanStepAction.UpdateSchedule to stringResource(R.string.plans_action_kind_update_schedule),
                            PlanStepAction.OverrideOccurrence to stringResource(R.string.plans_action_kind_override_occurrence),
                        ),
                    value = step.action,
                    onChange = { act -> onUpdateStep(index) { it.copy(action = act) } },
                    modifier = Modifier.padding(top = 6.dp),
                )
                OutlinedTextField(
                    value = step.label,
                    onValueChange = { text -> onUpdateStep(index) { it.copy(label = text) } },
                    modifier = Modifier.fillMaxWidth().padding(top = 6.dp),
                    singleLine = true,
                    label = { Text(stringResource(R.string.plans_field_step_label)) },
                )
                if (editor.steps.size > 1) {
                    TextButton(onClick = { onRemoveStep(index) }) { Text(stringResource(R.string.plans_action_remove_step), color = TaskRxColors.Error) }
                }
                HorizontalDivider(Modifier.padding(top = 8.dp), color = TaskRxColors.Divider)
            }
        }

        TextButton(onClick = onAddStep, modifier = Modifier.padding(top = 8.dp)) { Text(stringResource(R.string.plans_action_add_step)) }

        state.error?.let { ErrorText(it, Modifier.padding(top = 12.dp)) }

        PrimaryButton(
            label = stringResource(R.string.plans_action_save_and_review),
            onClick = onSave,
            modifier = Modifier.padding(top = 16.dp),
            enabled = editor.canSave,
            busy = state.busy,
        )
        TextButton(onClick = onCancel, modifier = Modifier.padding(top = 8.dp)) { Text(stringResource(R.string.plans_action_cancel)) }
    }
}

@Composable
private fun PlanProposalReviewScreen(
    review: PlanReviewState,
    busy: Boolean,
    error: String?,
    onShiftAnchorAt: (Long) -> Unit,
    onToggleProposal: (String) -> Unit,
    onApprove: () -> Unit,
    onDismiss: () -> Unit,
    now: () -> Long,
    zone: ZoneId,
    modifier: Modifier = Modifier,
) {
    Column(modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(16.dp)) {
        Text(review.plan.name, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
        HintText(stringResource(R.string.plans_review_hint))

        InstantField(
            label = stringResource(R.string.plans_field_anchor),
            hint = stringResource(R.string.plans_review_anchor_hint),
            value = review.shiftAnchorAt,
            onChange = onShiftAnchorAt,
            now = now,
        )

        FieldLabel(
            stringResource(R.string.plans_review_proposed_changes, review.selectedApplicable.size, review.applicableProposals.size),
        )
        for (proposal in review.proposals) {
            PlanProposalCard(
                proposal = proposal,
                selected = proposal.stepId in review.selectedStepIds,
                onToggle = { onToggleProposal(proposal.stepId) },
                zone = zone,
            )
        }

        error?.let { ErrorText(it, Modifier.padding(top = 12.dp)) }

        val canSubmit = review.selectedApplicable.isNotEmpty() || review.shiftAnchorAt != review.plan.anchorAt
        PrimaryButton(
            label =
                if (review.selectedApplicable.isEmpty()) stringResource(R.string.plans_action_save_anchor_only)
                else stringResource(R.string.plans_action_approve_apply, review.selectedApplicable.size),
            onClick = onApprove,
            modifier = Modifier.padding(top = 20.dp).testTag("approve_plan_proposals_button"),
            enabled = canSubmit,
            busy = busy,
        )
        TextButton(onClick = onDismiss, modifier = Modifier.padding(top = 8.dp)) { Text(stringResource(R.string.plans_action_dismiss)) }
    }
}

@Composable
private fun PlanProposalCard(
    proposal: PlanProposal,
    selected: Boolean,
    onToggle: () -> Unit,
    zone: ZoneId,
) {
    Row(
        Modifier.fillMaxWidth().padding(vertical = 8.dp),
        verticalAlignment = Alignment.Top,
    ) {
        if (proposal.applies) {
            Checkbox(checked = selected, onCheckedChange = { onToggle() })
        }
        Column(Modifier.weight(1f).padding(start = if (proposal.applies) 4.dp else 0.dp)) {
            Text(
                proposal.reminderName ?: proposal.reminderId,
                style = MaterialTheme.typography.bodyLarge,
                fontWeight = FontWeight.SemiBold,
            )
            proposal.label?.let {
                Text(it, color = TaskRxColors.Secondary, style = MaterialTheme.typography.bodySmall)
            }
            when (val change = proposal.change) {
                is PlanProposedChange.UpdateSchedule ->
                    Text(
                        stringResource(R.string.plans_proposal_update_schedule, describeSchedule(change.schedule, zone)),
                        Modifier.padding(top = 2.dp),
                        style = MaterialTheme.typography.bodyMedium,
                    )
                is PlanProposedChange.AddOverride ->
                    Text(
                        stringResource(
                            R.string.plans_proposal_add_override,
                            formatFullDayTime(change.occurrenceOverride.from, zone),
                            formatFullDayTime(change.occurrenceOverride.to, zone),
                        ),
                        Modifier.padding(top = 2.dp),
                        style = MaterialTheme.typography.bodyMedium,
                    )
                null -> Unit
            }
            proposal.refusal?.let { refusal ->
                HintText(planRefusalText(refusal))
            }
        }
    }
    HorizontalDivider(color = TaskRxColors.Divider)
}
