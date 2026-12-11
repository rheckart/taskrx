package com.taskrx.mobile.ui.sync

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import com.taskrx.mobile.R
import com.taskrx.mobile.ui.TaskRxColors
import com.taskrx.mobile.ui.components.EmptyState
import com.taskrx.mobile.ui.components.ErrorText
import com.taskrx.mobile.ui.components.PrimaryButton

/**
 * Displays pending encrypted event count, any sync error message, and a "Sync now" trigger.
 */
@Composable
fun SyncProblemsContent(
    state: SyncProblemsState,
    onSyncNow: () -> Unit,
    modifier: Modifier = Modifier,
) {
    if (!state.loading && state.pendingCount == 0L && state.lastError == null) {
        Column(modifier.fillMaxSize().padding(16.dp)) {
            EmptyState(
                stringResource(R.string.sync_empty_title),
                stringResource(R.string.sync_empty_body),
                Modifier.weight(1f),
            )
            PrimaryButton(stringResource(R.string.sync_action_sync_now), onSyncNow, enabled = !state.syncing, busy = state.syncing)
        }
        return
    }
    Column(modifier.fillMaxSize().padding(16.dp)) {
        Text(
            if (state.pendingCount == 1L) {
                stringResource(R.string.sync_pending_one)
            } else {
                stringResource(R.string.sync_pending_other, state.pendingCount)
            },
            style = MaterialTheme.typography.bodyMedium,
        )
        Text(
            stringResource(R.string.sync_nothing_lost_hint),
            Modifier.padding(top = 6.dp),
            color = TaskRxColors.Secondary,
        )
        state.lastError?.let { ErrorText(it, Modifier.padding(top = 12.dp)) }
        PrimaryButton(
            stringResource(R.string.sync_action_sync_now),
            onSyncNow,
            Modifier.padding(top = 16.dp),
            enabled = !state.syncing,
            busy = state.syncing,
        )
    }
}
