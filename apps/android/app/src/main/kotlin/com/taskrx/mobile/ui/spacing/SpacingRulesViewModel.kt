package com.taskrx.mobile.ui.spacing

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.taskrx.core.domain.Reminder
import com.taskrx.core.domain.SpacingRule
import com.taskrx.mobile.AppContainer
import com.taskrx.mobile.R
import com.taskrx.mobile.ui.components.ToastKind
import com.taskrx.mobile.ui.components.ToastRequest
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

data class SpacingRulesState(
    val loading: Boolean = true,
    val refreshing: Boolean = false,
    val error: String? = null,
    val rules: List<SpacingRule> = emptyList(),
    val reminders: List<Reminder> = emptyList(),
    val adding: Boolean = false,
    val editingRuleId: String? = null,
    val reminderAId: String? = null,
    val reminderBId: String? = null,
    val minGapMinutesText: String = "240",
    val label: String = "",
    val saving: Boolean = false,
) {
    val parsedGapMinutes: Int? get() = minGapMinutesText.trim().toIntOrNull()?.takeIf { it > 0 }

    val canSave: Boolean
        get() =
            !saving &&
                !reminderAId.isNullOrBlank() &&
                !reminderBId.isNullOrBlank() &&
                reminderAId != reminderBId &&
                parsedGapMinutes != null

    val reminderNamesById: Map<String, String>
        get() = reminders.associate { it.id to it.name }
}

/**
 * Manages user-declared Spacing Rules for the active profile (ADR 0024).
 * Purely user-declared timing rules; zero clinical adjudication.
 */
class SpacingRulesViewModel(private val app: AppContainer) : ViewModel() {
    private val mutable = MutableStateFlow(SpacingRulesState())
    val state: StateFlow<SpacingRulesState> = mutable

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
            val rules = app.spacingRules.active(userId, profileId = profileId)
            mutable.update { current ->
                current.copy(
                    loading = false,
                    refreshing = false,
                    error = null,
                    reminders = reminders,
                    rules = rules,
                )
            }
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            mutable.update {
                it.copy(
                    loading = false,
                    refreshing = false,
                    error = e.message ?: app.appContext.getString(R.string.spacing_error_load_failed),
                )
            }
        }
    }

    fun startAdd() {
        mutable.update { current ->
            val first = current.reminders.getOrNull(0)?.id
            val second = current.reminders.getOrNull(1)?.id
            current.copy(
                adding = true,
                editingRuleId = null,
                reminderAId = first,
                reminderBId = second,
                minGapMinutesText = "240",
                label = "",
                error = null,
            )
        }
    }

    fun startEdit(rule: SpacingRule) {
        mutable.update {
            it.copy(
                adding = true,
                editingRuleId = rule.id,
                reminderAId = rule.reminderAId,
                reminderBId = rule.reminderBId,
                minGapMinutesText = rule.minGapMinutes.toString(),
                label = rule.label.orEmpty(),
                error = null,
            )
        }
    }

    fun cancelForm() = mutable.update { it.copy(adding = false, editingRuleId = null, error = null) }

    fun setReminderA(id: String) =
        mutable.update { current ->
            val nextB = if (current.reminderBId == id) current.reminders.firstOrNull { it.id != id }?.id else current.reminderBId
            current.copy(reminderAId = id, reminderBId = nextB)
        }

    fun setReminderB(id: String) = mutable.update { it.copy(reminderBId = id) }

    fun setMinGapMinutesText(text: String) = mutable.update { it.copy(minGapMinutesText = text) }

    fun setLabel(label: String) = mutable.update { it.copy(label = label) }

    fun save(): Job =
        viewModelScope.launch {
            val current = mutable.value
            val aId = current.reminderAId ?: return@launch
            val bId = current.reminderBId ?: return@launch
            val gap = current.parsedGapMinutes ?: return@launch
            if (!current.canSave) return@launch
            mutable.update { it.copy(saving = true, error = null) }
            try {
                val userId = app.session.userId
                val profileId = app.activeProfileId.value
                app.spacingRules.upsert(
                    userId = userId,
                    profileId = profileId,
                    reminderAId = aId,
                    reminderBId = bId,
                    minGapMinutes = gap,
                    label = current.label.trim().ifEmpty { null },
                    id = current.editingRuleId,
                )
                app.notifications.rescheduleAfterWrite(userId)
                app.toaster.show(
                    ToastRequest(
                        app.appContext.getString(
                            if (current.editingRuleId == null) R.string.spacing_toast_added else R.string.spacing_toast_updated,
                        ),
                        ToastKind.Success,
                    ),
                )
                mutable.update { it.copy(saving = false, adding = false, editingRuleId = null) }
                load()
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                mutable.update { it.copy(saving = false, error = e.message ?: app.appContext.getString(R.string.spacing_error_save_failed)) }
            }
        }

    fun delete(ruleId: String): Job =
        viewModelScope.launch {
            try {
                val userId = app.session.userId
                app.spacingRules.delete(ruleId)
                app.notifications.rescheduleAfterWrite(userId)
                app.toaster.show(ToastRequest(app.appContext.getString(R.string.spacing_toast_removed), ToastKind.Success))
                load()
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                app.toaster.show(ToastRequest(app.appContext.getString(R.string.spacing_toast_remove_failed), ToastKind.Error))
            }
        }
}
