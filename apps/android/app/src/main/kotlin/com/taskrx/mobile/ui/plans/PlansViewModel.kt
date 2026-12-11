package com.taskrx.mobile.ui.plans

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.taskrx.core.domain.Plan
import com.taskrx.core.domain.PlanStep
import com.taskrx.core.domain.PlanStepAction
import com.taskrx.core.domain.PlanStepOffset
import com.taskrx.core.domain.Reminder
import com.taskrx.core.plan.PlanProposal
import com.taskrx.core.plan.planProposals
import com.taskrx.mobile.AppContainer
import com.taskrx.mobile.R
import com.taskrx.mobile.data.InstanceFilter
import com.taskrx.mobile.ui.components.ToastKind
import com.taskrx.mobile.ui.components.ToastRequest
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

enum class StepOffsetKind {
    MinutesFromAnchor,
    CivilDayTime,
}

data class PlanStepDraft(
    val id: String,
    val reminderId: String,
    val offsetKind: StepOffsetKind = StepOffsetKind.MinutesFromAnchor,
    val offsetMinutesText: String = "0",
    val offsetDaysText: String = "0",
    val timeText: String = "09:00",
    val action: PlanStepAction = PlanStepAction.UpdateSchedule,
    val label: String = "",
) {
    fun toPlanStep(): PlanStep? {
        if (reminderId.isBlank()) return null
        val offset =
            when (offsetKind) {
                StepOffsetKind.MinutesFromAnchor -> {
                    val mins = offsetMinutesText.trim().toLongOrNull() ?: return null
                    PlanStepOffset.MinutesFromAnchor(mins)
                }
                StepOffsetKind.CivilDayTime -> {
                    val days = offsetDaysText.trim().toIntOrNull() ?: return null
                    val time = timeText.trim()
                    if (!HH_MM_REGEX.matches(time)) return null
                    PlanStepOffset.CivilDayTime(days, time)
                }
            }
        return PlanStep(
            id = id,
            reminderId = reminderId,
            offset = offset,
            action = action,
            label = label.trim().ifEmpty { null },
        )
    }

    companion object {
        private val HH_MM_REGEX = Regex("^([01]?\\d|2[0-3]):[0-5]\\d$")

        fun fromStep(step: PlanStep): PlanStepDraft =
            when (val off = step.offset) {
                is PlanStepOffset.MinutesFromAnchor ->
                    PlanStepDraft(
                        id = step.id,
                        reminderId = step.reminderId,
                        offsetKind = StepOffsetKind.MinutesFromAnchor,
                        offsetMinutesText = off.offsetMinutes.toString(),
                        action = step.action,
                        label = step.label.orEmpty(),
                    )
                is PlanStepOffset.CivilDayTime ->
                    PlanStepDraft(
                        id = step.id,
                        reminderId = step.reminderId,
                        offsetKind = StepOffsetKind.CivilDayTime,
                        offsetDaysText = off.offsetDays.toString(),
                        timeText = off.time,
                        action = step.action,
                        label = step.label.orEmpty(),
                    )
            }
    }
}

data class PlanEditorState(
    val editingPlanId: String? = null,
    val name: String = "",
    val anchorAt: Long,
    val steps: List<PlanStepDraft> = emptyList(),
) {
    val canSave: Boolean
        get() = name.trim().isNotEmpty() && steps.isNotEmpty() && steps.all { it.toPlanStep() != null }
}

data class PlanReviewState(
    val plan: Plan,
    val shiftAnchorAt: Long,
    val proposals: List<PlanProposal>,
    val selectedStepIds: Set<String>,
) {
    val applicableProposals: List<PlanProposal> get() = proposals.filter { it.applies }
    val selectedApplicable: List<PlanProposal> get() = applicableProposals.filter { it.stepId in selectedStepIds }
}

data class PlansState(
    val loading: Boolean = true,
    val refreshing: Boolean = false,
    val error: String? = null,
    val plans: List<Plan> = emptyList(),
    val reminders: List<Reminder> = emptyList(),
    val editor: PlanEditorState? = null,
    val review: PlanReviewState? = null,
    val busy: Boolean = false,
) {
    val reminderNamesById: Map<String, String> get() = reminders.associate { it.id to it.name }
}

/**
 * Manages profile-scoped Anchored Plans and human-approved Plan Proposals (ADR 0024).
 *
 * Strictly separate from external Notices (ADR 0014): creating/editing a Plan or shifting `T0`
 * never modifies a Reminder until the user reviews and explicitly approves proposals.
 */
class PlansViewModel(
    private val app: AppContainer,
    private val zone: () -> ZoneId = { ZoneId.systemDefault() },
) : ViewModel() {
    private val mutable = MutableStateFlow(PlansState())
    val state: StateFlow<PlansState> = mutable
    private var stepCounter = 0

    fun refresh(pulled: Boolean = false): Job =
        viewModelScope.launch {
            if (pulled) {
                mutable.update { it.copy(refreshing = true) }
                app.sync?.syncNow()
            }
            load()
        }

    private suspend fun load() {
        try {
            val userId = app.session.userId
            val profileId = app.activeProfileId.value
            val reminders = app.reminders.list(userId, includeInactive = false, profileId = profileId).sortedBy { it.name.lowercase() }
            val plans = app.plans.active(userId, profileId = profileId)
            mutable.update {
                it.copy(
                    loading = false,
                    refreshing = false,
                    error = null,
                    reminders = reminders,
                    plans = plans,
                )
            }
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            mutable.update {
                it.copy(
                    loading = false,
                    refreshing = false,
                    error = e.message ?: app.appContext.getString(R.string.plans_error_load_failed),
                )
            }
        }
    }

    fun startCreate() {
        val firstReminder = mutable.value.reminders.firstOrNull()?.id.orEmpty()
        val defaultAnchor = app.clock() + 24 * 60 * 60_000L
        stepCounter += 1
        mutable.update {
            it.copy(
                editor =
                    PlanEditorState(
                        editingPlanId = null,
                        name = "",
                        anchorAt = defaultAnchor,
                        steps =
                            if (firstReminder.isNotEmpty()) {
                                listOf(PlanStepDraft(id = "step-$stepCounter", reminderId = firstReminder))
                            } else {
                                emptyList()
                            },
                    ),
                review = null,
                error = null,
            )
        }
    }

    fun startEdit(plan: Plan) {
        mutable.update {
            it.copy(
                editor =
                    PlanEditorState(
                        editingPlanId = plan.id,
                        name = plan.name,
                        anchorAt = plan.anchorAt,
                        steps = plan.steps.map(PlanStepDraft::fromStep),
                    ),
                review = null,
                error = null,
            )
        }
    }

    fun cancelEditor() = mutable.update { it.copy(editor = null, error = null) }

    fun setEditorName(name: String) = updateEditor { it.copy(name = name) }

    fun setEditorAnchorAt(anchorAt: Long) = updateEditor { it.copy(anchorAt = anchorAt) }

    fun addStep() {
        val firstReminder = mutable.value.reminders.firstOrNull()?.id ?: return
        stepCounter += 1
        updateEditor { ed ->
            ed.copy(steps = ed.steps + PlanStepDraft(id = "step-$stepCounter-${app.clock()}", reminderId = firstReminder))
        }
    }

    fun updateStep(index: Int, transform: (PlanStepDraft) -> PlanStepDraft) {
        updateEditor { ed ->
            if (index !in ed.steps.indices) ed
            else ed.copy(steps = ed.steps.mapIndexed { i, s -> if (i == index) transform(s) else s })
        }
    }

    fun removeStep(index: Int) {
        updateEditor { ed ->
            if (index !in ed.steps.indices) ed else ed.copy(steps = ed.steps.filterIndexed { i, _ -> i != index })
        }
    }

    private fun updateEditor(transform: (PlanEditorState) -> PlanEditorState) {
        mutable.update { current -> current.editor?.let { current.copy(editor = transform(it)) } ?: current }
    }

    /** Saves the Plan ONLY (never mutates Reminders) and immediately opens proposal review. */
    fun savePlan(): Job =
        viewModelScope.launch {
            val ed = mutable.value.editor ?: return@launch
            if (!ed.canSave || mutable.value.busy) return@launch
            val steps = ed.steps.mapNotNull { it.toPlanStep() }
            if (steps.size != ed.steps.size) return@launch
            mutable.update { it.copy(busy = true, error = null) }
            try {
                val userId = app.session.userId
                val profileId = app.activeProfileId.value
                val saved =
                    app.plans.upsert(
                        userId = userId,
                        profileId = profileId,
                        name = ed.name.trim(),
                        anchorAt = ed.anchorAt,
                        anchorDate = civilDateFor(ed.anchorAt),
                        steps = steps,
                        id = ed.editingPlanId,
                    )
                mutable.update { it.copy(busy = false, editor = null) }
                app.toaster.show(ToastRequest(app.appContext.getString(R.string.plans_toast_saved), ToastKind.Info))
                load()
                openReviewLocked(saved)
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                mutable.update { it.copy(busy = false, error = e.message ?: app.appContext.getString(R.string.plans_error_save_failed)) }
            }
        }

    fun openReview(plan: Plan): Job =
        viewModelScope.launch {
            openReviewLocked(plan)
        }

    private suspend fun openReviewLocked(plan: Plan) {
        try {
            val userId = app.session.userId
            val allReminders = app.reminders.list(userId, includeInactive = true)
            val instances = app.instances.list(InstanceFilter(userId = userId))
            val proposals = planProposals(plan, allReminders, instances, app.clock(), zone())
            mutable.update {
                it.copy(
                    review =
                        PlanReviewState(
                            plan = plan,
                            shiftAnchorAt = plan.anchorAt,
                            proposals = proposals,
                            selectedStepIds = proposals.filter { p -> p.applies }.mapTo(LinkedHashSet()) { p -> p.stepId },
                        ),
                    error = null,
                )
            }
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            mutable.update { it.copy(error = e.message ?: app.appContext.getString(R.string.plans_error_preview_failed)) }
        }
    }

    fun dismissReview() = mutable.update { it.copy(review = null, error = null) }

    fun setShiftAnchorAt(anchorAt: Long): Job =
        viewModelScope.launch {
            val current = mutable.value.review ?: return@launch
            val previewPlan =
                current.plan.copy(
                    anchorAt = anchorAt,
                    anchorDate = civilDateFor(anchorAt),
                )
            try {
                val userId = app.session.userId
                val allReminders = app.reminders.list(userId, includeInactive = true)
                val instances = app.instances.list(InstanceFilter(userId = userId))
                val proposals = planProposals(previewPlan, allReminders, instances, app.clock(), zone())
                mutable.update { state ->
                    state.copy(
                        review =
                            PlanReviewState(
                                plan = current.plan,
                                shiftAnchorAt = anchorAt,
                                proposals = proposals,
                                selectedStepIds = proposals.filter { p -> p.applies }.mapTo(LinkedHashSet()) { p -> p.stepId },
                            ),
                    )
                }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                mutable.update { it.copy(error = e.message ?: app.appContext.getString(R.string.plans_error_shift_failed)) }
            }
        }

    fun toggleProposalSelection(stepId: String) {
        mutable.update { state ->
            val review = state.review ?: return@update state
            val next =
                if (stepId in review.selectedStepIds) review.selectedStepIds - stepId
                else review.selectedStepIds + stepId
            state.copy(review = review.copy(selectedStepIds = next))
        }
    }

    /**
     * Persists any shifted anchor `T0` on the Plan and applies the explicitly selected proposals
     * to their target Reminders, then reschedules notifications.
     */
    fun approveSelectedProposals(): Job =
        viewModelScope.launch {
            val review = mutable.value.review ?: return@launch
            val selected = review.selectedApplicable
            if (mutable.value.busy) return@launch
            mutable.update { it.copy(busy = true, error = null) }
            try {
                val userId = app.session.userId
                if (review.shiftAnchorAt != review.plan.anchorAt) {
                    app.plans.shiftAnchor(
                        planId = review.plan.id,
                        anchorAt = review.shiftAnchorAt,
                        anchorDate = civilDateFor(review.shiftAnchorAt),
                    )
                }
                if (selected.isNotEmpty()) {
                    app.plans.applyProposals(selected)
                    app.notifications.rescheduleAfterWrite(userId)
                }
                val message =
                    if (selected.isEmpty()) {
                        app.appContext.getString(R.string.plans_toast_anchor_updated)
                    } else if (selected.size == 1) {
                        app.appContext.getString(R.string.plans_toast_applied_one, selected.size)
                    } else {
                        app.appContext.getString(R.string.plans_toast_applied_other, selected.size)
                    }
                app.toaster.show(ToastRequest(message, ToastKind.Success))
                mutable.update { it.copy(busy = false, review = null) }
                load()
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                mutable.update { it.copy(busy = false, error = e.message ?: app.appContext.getString(R.string.plans_error_apply_failed)) }
            }
        }

    fun deletePlan(planId: String): Job =
        viewModelScope.launch {
            try {
                app.plans.delete(planId)
                app.toaster.show(ToastRequest(app.appContext.getString(R.string.plans_toast_removed), ToastKind.Success))
                load()
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                app.toaster.show(ToastRequest(app.appContext.getString(R.string.plans_toast_remove_failed), ToastKind.Error))
            }
        }

    private fun civilDateFor(ms: Long): String =
        Instant.ofEpochMilli(ms).atZone(zone()).toLocalDate().format(DateTimeFormatter.ISO_LOCAL_DATE)
}
