package com.taskrx.mobile.ui.answer

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.taskrx.core.batch.BatchAction
import com.taskrx.core.domain.InstanceStatus
import com.taskrx.core.domain.isAnswerable
import com.taskrx.core.timeline.TimelineRow
import com.taskrx.mobile.R
import com.taskrx.mobile.format.formatDayTime
import com.taskrx.mobile.format.statusLabel
import com.taskrx.mobile.ui.TaskRxColors
import com.taskrx.mobile.ui.components.PrimaryButton

/**
 * Quick-answer list for all medications in one `(profileId, scheduledTime, batchGroup)` slot,
 * reached by tapping a merged medication slot notification.
 */
@Composable
fun SlotAnswerContent(
    state: SlotAnswerState,
    onAnswerAll: (BatchAction) -> Unit,
    onAnswerOne: (String, BatchAction) -> Unit,
    onOpenAnswer: (TimelineRow) -> Unit,
    onDone: () -> Unit,
    modifier: Modifier = Modifier,
) {
    when (state) {
        SlotAnswerState.Loading -> {
            val loadingCd = stringResource(R.string.common_loading)
            Column(
                modifier.fillMaxSize(),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.Center,
            ) {
                CircularProgressIndicator(Modifier.semantics { contentDescription = loadingCd })
            }
        }
        SlotAnswerState.InvalidLink ->
            SlotProblem(
                title = stringResource(R.string.slot_invalid_link_title),
                body = stringResource(R.string.slot_invalid_link_body),
                onDone = onDone,
                modifier = modifier,
            )
        is SlotAnswerState.Failed ->
            SlotProblem(
                title = stringResource(R.string.answer_load_failed_title),
                body = state.message,
                onDone = onDone,
                modifier = modifier,
            )
        is SlotAnswerState.Loaded ->
            LoadedSlot(
                state = state,
                onAnswerAll = onAnswerAll,
                onAnswerOne = onAnswerOne,
                onOpenAnswer = onOpenAnswer,
                onDone = onDone,
                modifier = modifier,
            )
    }
}

@Composable
private fun SlotProblem(title: String, body: String, onDone: () -> Unit, modifier: Modifier) {
    Column(
        modifier.fillMaxSize().padding(24.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
    ) {
        Text(title, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
        Text(body, Modifier.padding(top = 8.dp), color = TaskRxColors.Secondary, textAlign = TextAlign.Center)
        PrimaryButton(stringResource(R.string.answer_go_to_my_day), onDone, Modifier.padding(top = 16.dp))
    }
}

@Composable
private fun LoadedSlot(
    state: SlotAnswerState.Loaded,
    onAnswerAll: (BatchAction) -> Unit,
    onAnswerOne: (String, BatchAction) -> Unit,
    onOpenAnswer: (TimelineRow) -> Unit,
    onDone: () -> Unit,
    modifier: Modifier,
) {
    val openCount = state.rows.count { isAnswerable(it.status) }
    val timeText = formatDayTime(state.scheduledTime)
    val headerTitle = state.profileName?.let { "[$it] $timeText" } ?: timeText

    Column(modifier.fillMaxSize()) {
        Column(
            Modifier
                .fillMaxWidth()
                .background(TaskRxColors.Panel)
                .padding(horizontal = 16.dp, vertical = 14.dp),
        ) {
            Text(headerTitle, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.Bold)
            Text(
                stringResource(R.string.slot_remaining_count, openCount),
                Modifier.padding(top = 2.dp),
                color = TaskRxColors.Secondary,
            )
            if (openCount >= 2) {
                Row(
                    Modifier.fillMaxWidth().padding(top = 8.dp),
                    horizontalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    TextButton(onClick = { onAnswerAll(BatchAction.Take) }, enabled = !state.busy) {
                        Text(stringResource(R.string.today_slot_take_all), fontWeight = FontWeight.SemiBold)
                    }
                    TextButton(onClick = { onAnswerAll(BatchAction.Snooze) }, enabled = !state.busy) {
                        Text(stringResource(R.string.today_slot_snooze_all), fontWeight = FontWeight.SemiBold)
                    }
                    TextButton(onClick = { onAnswerAll(BatchAction.Skip) }, enabled = !state.busy) {
                        Text(stringResource(R.string.today_slot_skip_all), fontWeight = FontWeight.SemiBold)
                    }
                }
            }
        }
        HorizontalDivider(color = TaskRxColors.Divider)

        LazyColumn(
            modifier = Modifier.weight(1f).fillMaxWidth(),
            contentPadding = PaddingValues(16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            if (openCount == 0) {
                item(key = "all-answered") {
                    Column(
                        Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(12.dp))
                            .background(TaskRxColors.SuccessTint)
                            .padding(20.dp),
                        horizontalAlignment = Alignment.CenterHorizontally,
                    ) {
                        Text(
                            stringResource(R.string.slot_all_answered_title),
                            color = TaskRxColors.SuccessText,
                            fontSize = 18.sp,
                            fontWeight = FontWeight.SemiBold,
                        )
                        Text(
                            stringResource(R.string.slot_all_answered_body),
                            Modifier.padding(top = 4.dp),
                            color = TaskRxColors.Secondary,
                            textAlign = TextAlign.Center,
                        )
                        PrimaryButton(
                            stringResource(R.string.answer_done),
                            onDone,
                            Modifier.padding(top = 16.dp),
                        )
                    }
                }
            }
            items(state.rows, key = { "${it.reminderId}-${it.scheduledTime}" }) { row ->
                SlotDoseCard(
                    row = row,
                    busy = state.busy,
                    onAnswerOne = { action -> onAnswerOne(row.reminderId, action) },
                    onOpen = { onOpenAnswer(row) },
                )
            }
        }
    }
}

@Composable
private fun SlotDoseCard(
    row: TimelineRow,
    busy: Boolean,
    onAnswerOne: (BatchAction) -> Unit,
    onOpen: () -> Unit,
) {
    val openCd = stringResource(R.string.slot_open_details_cd, row.name)
    val answerable = isAnswerable(row.status)
    val status = statusLabel(row)
    val statusColor =
        when (row.status) {
            InstanceStatus.Completed -> TaskRxColors.Completed
            InstanceStatus.Skipped -> TaskRxColors.Skipped
            InstanceStatus.Missed -> TaskRxColors.Error
            InstanceStatus.Snoozed -> TaskRxColors.Snoozed
            InstanceStatus.Pending -> TaskRxColors.Secondary
        }

    Column(
        Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(12.dp))
            .background(TaskRxColors.Panel)
            .clickable(role = Role.Button, onClickLabel = openCd, onClick = onOpen)
            .padding(horizontal = 16.dp, vertical = 12.dp),
    ) {
        Text(row.name, fontSize = 17.sp, fontWeight = FontWeight.SemiBold)
        row.dosage?.let {
            Text(it, Modifier.padding(top = 2.dp), color = TaskRxColors.Secondary)
        }
        if (status.isNotEmpty()) {
            Text(status, Modifier.padding(top = 4.dp), color = statusColor, fontWeight = FontWeight.Medium)
        }
        if (answerable) {
            val takeCd = stringResource(R.string.slot_take_cd, row.name)
            val snoozeCd = stringResource(R.string.slot_snooze_cd, row.name)
            val skipCd = stringResource(R.string.slot_skip_cd, row.name)
            Row(
                Modifier.fillMaxWidth().padding(top = 6.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                TextButton(
                    onClick = { onAnswerOne(BatchAction.Take) },
                    enabled = !busy,
                    modifier = Modifier.semantics { contentDescription = takeCd },
                ) {
                    Text(stringResource(R.string.today_take), color = TaskRxColors.CompleteButton, fontWeight = FontWeight.SemiBold)
                }
                if (row.status != InstanceStatus.Missed) {
                    TextButton(
                        onClick = { onAnswerOne(BatchAction.Snooze) },
                        enabled = !busy,
                        modifier = Modifier.semantics { contentDescription = snoozeCd },
                    ) {
                        Text(stringResource(R.string.slot_snooze), color = TaskRxColors.SnoozeButton, fontWeight = FontWeight.SemiBold)
                    }
                }
                TextButton(
                    onClick = { onAnswerOne(BatchAction.Skip) },
                    enabled = !busy,
                    modifier = Modifier.semantics { contentDescription = skipCd },
                ) {
                    Text(stringResource(R.string.today_skip), color = TaskRxColors.SkipButton, fontWeight = FontWeight.SemiBold)
                }
            }
        }
    }
}
