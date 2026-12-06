package com.taskrx.mobile.ui.sync

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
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
                "Everything is synced",
                "All encrypted events on this phone are up to date with your Relay.",
                Modifier.weight(1f),
            )
            PrimaryButton("Sync now", onSyncNow, enabled = !state.syncing, busy = state.syncing)
        }
        return
    }
    Column(modifier.fillMaxSize().padding(16.dp)) {
        Text(
            if (state.pendingCount == 1L) {
                "1 encrypted event is waiting on this phone to sync."
            } else {
                "${state.pendingCount} encrypted events are waiting on this phone to sync."
            },
            style = MaterialTheme.typography.bodyMedium,
        )
        Text(
            "Nothing is lost — every local record stays stored securely until synced.",
            Modifier.padding(top = 6.dp),
            color = TaskRxColors.Secondary,
        )
        state.lastError?.let { ErrorText(it, Modifier.padding(top = 12.dp)) }
        PrimaryButton(
            "Sync now",
            onSyncNow,
            Modifier.padding(top = 16.dp),
            enabled = !state.syncing,
            busy = state.syncing,
        )
    }
}
