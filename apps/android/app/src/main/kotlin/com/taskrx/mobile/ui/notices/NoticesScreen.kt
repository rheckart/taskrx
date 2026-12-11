package com.taskrx.mobile.ui.notices

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.taskrx.core.domain.MoveRefusal
import com.taskrx.core.domain.Notice
import com.taskrx.core.domain.NoticeResolution
import com.taskrx.core.domain.Reminder
import com.taskrx.core.domain.SourceKind
import com.taskrx.core.notices.Proposal
import com.taskrx.core.notices.ProposalRefusal
import com.taskrx.core.notices.ReadDate
import com.taskrx.mobile.R
import com.taskrx.mobile.format.formatDay
import com.taskrx.mobile.format.formatFullDayTime
import com.taskrx.mobile.ui.TaskRxColors
import com.taskrx.mobile.ui.components.EmptyState
import com.taskrx.mobile.ui.components.FieldLabel
import com.taskrx.mobile.ui.components.HintText
import com.taskrx.mobile.ui.components.ListScaffold
import com.taskrx.mobile.ui.components.PrimaryButton
import com.taskrx.mobile.ui.forms.InstantField
import java.time.ZoneId

/**
 * Notices a watched source admitted. Each shows where it came from, its subject, the sentence
 * that was kept and the date the reader found in it, then what the person can do: confirm a
 * move a rule proposed, apply the notice to a task by hand, make a one-off task, or put it
 * aside. Nothing moves on its own.
 */
@Composable
fun NoticesContent(
    state: NoticesState,
    onRefresh: () -> Unit,
    onBeginTask: (Notice) -> Unit,
    onDismiss: (Notice) -> Unit,
    onDraftAt: (Long) -> Unit,
    onSaveTask: () -> Unit,
    onCancelTask: () -> Unit,
    onApply: (Notice, Proposal) -> Unit = { _, _ -> },
    onBeginPick: (Notice) -> Unit = {},
    onPickTask: (Reminder) -> Unit = {},
    onCancelPick: () -> Unit = {},
    onBeginOccurrence: (Notice, Proposal) -> Unit = { _, _ -> },
    onChooseOccurrence: (Long) -> Unit = {},
    onCancelOccurrence: () -> Unit = {},
    modifier: Modifier = Modifier,
    now: () -> Long = System::currentTimeMillis,
    zone: ZoneId = ZoneId.systemDefault(),
) {
    val draft = state.draft
    if (draft != null) {
        Column(modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(16.dp)) {
            FieldLabel(stringResource(R.string.notices_draft_label), Modifier.padding(top = 0.dp))
            Text(draft.notice.title, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
            draft.notice.sentence?.let { Text(it, Modifier.padding(top = 4.dp), color = TaskRxColors.Secondary) }
            InstantField(
                label = stringResource(R.string.notices_draft_when_label),
                hint = stringResource(R.string.notices_draft_when_hint),
                value = draft.at,
                onChange = onDraftAt,
                now = now,
            )
            PrimaryButton(stringResource(R.string.notices_action_add_task), onSaveTask, Modifier.padding(top = 24.dp), busy = state.saving)
            TextButton(onClick = onCancelTask, modifier = Modifier.padding(top = 8.dp)) { Text(stringResource(R.string.notices_action_cancel)) }
        }
        return
    }

    val pick = state.pick
    if (pick != null) {
        Column(modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(16.dp)) {
            FieldLabel(stringResource(R.string.notices_pick_label), Modifier.padding(top = 0.dp))
            Text(pick.notice.title, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
            if (pick.tasks.isEmpty()) {
                HintText(stringResource(R.string.notices_pick_empty_hint))
            }
            for (task in pick.tasks) {
                OutlinedButton(
                    onClick = { onPickTask(task) },
                    modifier = Modifier.fillMaxWidth().padding(top = 8.dp),
                ) { Text(task.name) }
            }
            TextButton(onClick = onCancelPick, modifier = Modifier.padding(top = 8.dp)) { Text(stringResource(R.string.notices_action_cancel)) }
        }
        return
    }

    val occurrence = state.occurrencePick
    if (occurrence != null) {
        Column(modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(16.dp)) {
            FieldLabel(stringResource(R.string.notices_occurrence_label), Modifier.padding(top = 0.dp))
            Text(occurrence.proposal.reminder.name, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
            HintText(stringResource(R.string.notices_occurrence_hint, formatFullDayTime(occurrence.proposal.to, zone)))
            for (moment in occurrence.options) {
                OutlinedButton(
                    onClick = { onChooseOccurrence(moment) },
                    modifier = Modifier.fillMaxWidth().padding(top = 8.dp),
                ) { Text(formatFullDayTime(moment, zone)) }
            }
            TextButton(onClick = onCancelOccurrence, modifier = Modifier.padding(top = 8.dp)) { Text(stringResource(R.string.notices_action_cancel)) }
        }
        return
    }

    ListScaffold(
        loading = state.loading,
        error = state.error,
        refreshing = state.refreshing,
        onRefresh = onRefresh,
        skeletonRows = 4,
        loadingDescription = stringResource(R.string.notices_loading),
        modifier = modifier,
    ) {
        if (state.notices.isEmpty()) {
            item {
                EmptyState(
                    stringResource(R.string.notices_empty_title),
                    stringResource(R.string.notices_empty_body),
                    Modifier.fillParentMaxSize(),
                )
            }
        } else {
            item(key = "count") {
                Column(Modifier.fillMaxWidth().padding(16.dp)) {
                    Text(
                        if (state.unresolved == 1) {
                            stringResource(R.string.notices_waiting_one)
                        } else {
                            stringResource(R.string.notices_waiting_other, state.unresolved)
                        },
                        style = MaterialTheme.typography.titleMedium,
                        fontWeight = FontWeight.SemiBold,
                    )
                    HintText(stringResource(R.string.notices_waiting_hint))
                }
                HorizontalDivider(color = TaskRxColors.Divider)
            }
            items(state.notices, key = { it.id }) { notice ->
                NoticeRow(
                    notice = notice,
                    reading = state.readings[notice.id],
                    proposals = state.proposals[notice.id].orEmpty(),
                    zone = zone,
                    onBeginTask = onBeginTask,
                    onDismiss = onDismiss,
                    onApply = onApply,
                    onBeginPick = onBeginPick,
                    onBeginOccurrence = onBeginOccurrence,
                )
            }
        }
    }
}

@Composable
private fun NoticeRow(
    notice: Notice,
    reading: ReadDate?,
    proposals: List<Proposal>,
    zone: ZoneId,
    onBeginTask: (Notice) -> Unit,
    onDismiss: (Notice) -> Unit,
    onApply: (Notice, Proposal) -> Unit,
    onBeginPick: (Notice) -> Unit,
    onBeginOccurrence: (Notice, Proposal) -> Unit,
) {
    Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp)) {
        Text(sourceLabel(notice.sourceKind, notice.sourceValue), style = MaterialTheme.typography.labelMedium, color = TaskRxColors.Secondary)
        Text(notice.title, Modifier.padding(top = 2.dp), style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
        notice.sentence?.let {
            Text(it, Modifier.padding(top = 4.dp), style = MaterialTheme.typography.bodyMedium)
        }
        reading?.let {
            Text(readingLabel(it, zone), Modifier.padding(top = 4.dp), style = MaterialTheme.typography.bodySmall, color = TaskRxColors.Secondary)
        }
        Text(
            stringResource(R.string.notices_received, formatFullDayTime(notice.receivedAt, zone)),
            Modifier.padding(top = 4.dp),
            style = MaterialTheme.typography.bodySmall,
            color = TaskRxColors.Secondary,
        )

        for (proposal in proposals) {
            ProposalCard(notice, proposal, zone, onApply, onBeginOccurrence)
        }

        when (notice.resolution) {
            NoticeResolution.None -> {
                val newTaskCd = stringResource(R.string.notices_cd_new_task, notice.title)
                val applyToTaskCd = stringResource(R.string.notices_cd_apply_to_task, notice.title)
                val dismissCd = stringResource(R.string.notices_cd_dismiss, notice.title)
                Row(Modifier.padding(top = 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Button(
                        onClick = { onBeginTask(notice) },
                        modifier = Modifier.semantics { contentDescription = newTaskCd },
                    ) { Text(stringResource(R.string.notices_action_new_task)) }
                    OutlinedButton(
                        onClick = { onBeginPick(notice) },
                        modifier = Modifier.semantics { contentDescription = applyToTaskCd },
                    ) { Text(stringResource(R.string.notices_action_apply_to_task)) }
                    OutlinedButton(
                        onClick = { onDismiss(notice) },
                        modifier = Modifier.semantics { contentDescription = dismissCd },
                    ) { Text(stringResource(R.string.notices_action_dismiss)) }
                }
            }
            NoticeResolution.Applied -> StatusLine(stringResource(R.string.notices_status_applied))
            NoticeResolution.NewTask -> StatusLine(stringResource(R.string.notices_status_new_task))
            NoticeResolution.Dismissed -> StatusLine(stringResource(R.string.notices_status_dismissed))
        }
        HorizontalDivider(Modifier.padding(top = 12.dp), color = TaskRxColors.Divider)
    }
}

@Composable
private fun ProposalCard(
    notice: Notice,
    proposal: Proposal,
    zone: ZoneId,
    onApply: (Notice, Proposal) -> Unit,
    onBeginOccurrence: (Notice, Proposal) -> Unit,
) {
    Column(Modifier.fillMaxWidth().padding(top = 8.dp)) {
        Text(proposal.reminder.name, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
        val from = proposal.from
        if (from != null) {
            Text(
                stringResource(R.string.notices_proposal_move_range, formatFullDayTime(from, zone), formatFullDayTime(proposal.to, zone)),
                Modifier.padding(top = 2.dp),
                style = MaterialTheme.typography.bodyMedium,
            )
        } else {
            Text(
                stringResource(
                    R.string.notices_proposal_no_occurrence_near,
                    formatDay(proposal.date.atStartOfDay(zone).toInstant().toEpochMilli(), zone),
                ),
                Modifier.padding(top = 2.dp),
                style = MaterialTheme.typography.bodyMedium,
            )
        }
        Text(
            stringResource(R.string.notices_proposal_matched_quote, proposal.matchedText),
            Modifier.padding(top = 2.dp),
            style = MaterialTheme.typography.bodySmall,
            color = TaskRxColors.Secondary,
        )

        when (val refusal = proposal.refusal) {
            null -> {
                val applyCd = stringResource(R.string.notices_cd_apply_proposal, proposal.reminder.name)
                Row(Modifier.padding(top = 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Button(
                        onClick = { onApply(notice, proposal) },
                        modifier = Modifier.semantics { contentDescription = applyCd },
                    ) { Text(stringResource(R.string.notices_action_apply)) }
                    OutlinedButton(onClick = { onBeginOccurrence(notice, proposal) }) {
                        Text(stringResource(R.string.notices_action_different_occurrence))
                    }
                }
            }
            is ProposalRefusal.NoOccurrence -> HintText(stringResource(R.string.notices_refusal_no_occurrence))
            is ProposalRefusal.Move -> {
                HintText(refusalText(refusal.reason))
                if (from != null) {
                    OutlinedButton(onClick = { onBeginOccurrence(notice, proposal) }, modifier = Modifier.padding(top = 4.dp)) {
                        Text(stringResource(R.string.notices_action_different_occurrence))
                    }
                }
            }
        }
    }
}

@Composable
private fun StatusLine(text: String) {
    Text(text, Modifier.padding(top = 8.dp), style = MaterialTheme.typography.bodySmall, color = TaskRxColors.Secondary)
}

@Composable
private fun readingLabel(reading: ReadDate, zone: ZoneId): String =
    when (reading) {
        is ReadDate.Found -> {
            val day = reading.date.atStartOfDay(zone).toInstant().toEpochMilli()
            val formatted = if (reading.time == null) formatDay(day, zone) else formatFullDayTime(reading.moment(zone), zone)
            stringResource(R.string.notices_date_read, formatted)
        }
        is ReadDate.Unread -> stringResource(R.string.notices_no_date_found)
    }

@Composable
private fun refusalText(reason: MoveRefusal): String =
    stringResource(
        when (reason) {
            MoveRefusal.NotATask -> R.string.notices_refusal_not_a_task
            MoveRefusal.NotAfter -> R.string.notices_refusal_not_after
            MoveRefusal.InThePast -> R.string.notices_refusal_in_the_past
            MoveRefusal.TooLate -> R.string.notices_refusal_too_late
            MoveRefusal.AlreadyAnswered -> R.string.notices_refusal_already_answered
            MoveRefusal.InProgress -> R.string.notices_refusal_in_progress
            MoveRefusal.InAPause -> R.string.notices_refusal_in_a_pause
        },
    )

@Composable
private fun sourceLabel(kind: SourceKind, value: String): String =
    when (kind) {
        SourceKind.Email -> stringResource(R.string.notices_source_email, value)
        SourceKind.App -> stringResource(R.string.notices_source_app, value)
        SourceKind.Share -> stringResource(R.string.notices_source_share)
    }
