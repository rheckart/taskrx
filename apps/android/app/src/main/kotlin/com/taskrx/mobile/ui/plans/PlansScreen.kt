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
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import com.taskrx.core.domain.Plan
import com.taskrx.core.domain.PlanStepAction
import com.taskrx.core.plan.PlanProposal
import com.taskrx.core.plan.PlanProposedChange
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
        loadingDescription = "Loading anchored plans",
        modifier = modifier,
    ) {
        item(key = "header") {
            Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp)) {
                HintText("Coordinate related reminders around one anchor moment T0. Shifting T0 creates proposals for you to approve — nothing changes automatically.")
                TextButton(
                    onClick = onStartCreate,
                    enabled = state.reminders.isNotEmpty(),
                    modifier = Modifier.padding(top = 4.dp).testTag("add_plan_button"),
                ) { Text("+ New anchored plan") }
            }
            HorizontalDivider(color = TaskRxColors.Divider)
        }
        if (state.plans.isEmpty()) {
            item {
                EmptyState(
                    "No anchored plans",
                    if (state.reminders.isEmpty()) {
                        "Add reminders in this profile first, then coordinate them around an anchor moment."
                    } else {
                        "Create a plan to coordinate prep or recovery reminders around one date and time."
                    },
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
            "Anchor T0: ${formatFullDayTime(plan.anchorAt, zone)}",
            Modifier.padding(top = 2.dp),
            color = TaskRxColors.BodyText,
            style = MaterialTheme.typography.bodyMedium,
        )
        Text(
            "${plan.steps.size} ${if (plan.steps.size == 1) "step" else "steps"}",
            Modifier.padding(top = 2.dp),
            color = TaskRxColors.Secondary,
            style = MaterialTheme.typography.bodySmall,
        )
        Row(Modifier.padding(top = 6.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            OutlinedButton(onClick = onReview) { Text("Shift / review proposals") }
            TextButton(onClick = onEdit) { Text("Edit") }
            TextButton(onClick = onDelete) { Text("Remove", color = TaskRxColors.Error) }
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
            if (editor.editingPlanId == null) "New anchored plan" else "Edit anchored plan",
            style = MaterialTheme.typography.titleMedium,
            fontWeight = FontWeight.SemiBold,
        )
        HintText("Saving a plan does not modify any reminder until you review and approve its proposals.")

        FieldLabel("Plan name")
        OutlinedTextField(
            value = editor.name,
            onValueChange = onName,
            modifier = Modifier.fillMaxWidth().padding(top = 4.dp).testTag("plan_name_input"),
            singleLine = true,
            placeholder = { Text("e.g. Procedure prep") },
        )

        InstantField(
            label = "Anchor moment (T0)",
            hint = "All steps are calculated relative to this moment.",
            value = editor.anchorAt,
            onChange = onAnchorAt,
            now = now,
        )

        FieldLabel("Steps")
        for ((index, step) in editor.steps.withIndex()) {
            Column(Modifier.fillMaxWidth().padding(top = 8.dp)) {
                Text("Step ${index + 1}", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                ChoiceRow(
                    options = state.reminders.map { it.id to it.name },
                    value = step.reminderId,
                    onChange = { remId -> onUpdateStep(index) { it.copy(reminderId = remId) } },
                )
                ChoiceRow(
                    options =
                        listOf(
                            StepOffsetKind.MinutesFromAnchor to "Minutes from T0",
                            StepOffsetKind.CivilDayTime to "Days & clock time",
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
                            label = { Text("Offset minutes (negative = before T0)") },
                            keyboardOptions = androidx.compose.foundation.text.KeyboardOptions(keyboardType = KeyboardType.Number),
                        )
                    StepOffsetKind.CivilDayTime -> {
                        Row(Modifier.fillMaxWidth().padding(top = 6.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            OutlinedTextField(
                                value = step.offsetDaysText,
                                onValueChange = { text -> onUpdateStep(index) { it.copy(offsetDaysText = text) } },
                                modifier = Modifier.weight(1f),
                                singleLine = true,
                                label = { Text("Days (+/-)") },
                                keyboardOptions = androidx.compose.foundation.text.KeyboardOptions(keyboardType = KeyboardType.Number),
                            )
                            OutlinedTextField(
                                value = step.timeText,
                                onValueChange = { text -> onUpdateStep(index) { it.copy(timeText = text) } },
                                modifier = Modifier.weight(1f),
                                singleLine = true,
                                label = { Text("Time (HH:MM)") },
                            )
                        }
                    }
                }
                ChoiceRow(
                    options =
                        listOf(
                            PlanStepAction.UpdateSchedule to "Update schedule",
                            PlanStepAction.OverrideOccurrence to "Move one occurrence (tasks)",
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
                    label = { Text("Step label (optional)") },
                )
                if (editor.steps.size > 1) {
                    TextButton(onClick = { onRemoveStep(index) }) { Text("Remove step", color = TaskRxColors.Error) }
                }
                HorizontalDivider(Modifier.padding(top = 8.dp), color = TaskRxColors.Divider)
            }
        }

        TextButton(onClick = onAddStep, modifier = Modifier.padding(top = 8.dp)) { Text("+ Add step") }

        state.error?.let { ErrorText(it, Modifier.padding(top = 12.dp)) }

        PrimaryButton(
            label = "Save plan & review proposals",
            onClick = onSave,
            modifier = Modifier.padding(top = 16.dp),
            enabled = editor.canSave,
            busy = state.busy,
        )
        TextButton(onClick = onCancel, modifier = Modifier.padding(top = 8.dp)) { Text("Cancel") }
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
        HintText("Nothing changes until you explicitly approve. External notices remain separate and never move medications.")

        InstantField(
            label = "Anchor moment (T0)",
            hint = "Shift T0 to preview updated proposals for each step.",
            value = review.shiftAnchorAt,
            onChange = onShiftAnchorAt,
            now = now,
        )

        FieldLabel("Proposed changes (${review.selectedApplicable.size} of ${review.applicableProposals.size} selected)")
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
                if (review.selectedApplicable.isEmpty()) "Save anchor only"
                else "Approve & apply (${review.selectedApplicable.size})",
            onClick = onApprove,
            modifier = Modifier.padding(top = 20.dp).testTag("approve_plan_proposals_button"),
            enabled = canSubmit,
            busy = busy,
        )
        TextButton(onClick = onDismiss, modifier = Modifier.padding(top = 8.dp)) { Text("Dismiss") }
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
                        "Update schedule → ${describeSchedule(change.schedule, zone)}",
                        Modifier.padding(top = 2.dp),
                        style = MaterialTheme.typography.bodyMedium,
                    )
                is PlanProposedChange.AddOverride ->
                    Text(
                        "Move occurrence: ${formatFullDayTime(change.occurrenceOverride.from, zone)} → ${formatFullDayTime(change.occurrenceOverride.to, zone)}",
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
