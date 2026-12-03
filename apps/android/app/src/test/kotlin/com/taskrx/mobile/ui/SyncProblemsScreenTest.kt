package com.taskrx.mobile.ui

import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import com.taskrx.core.sync.SyncBadge
import com.taskrx.mobile.ui.sync.SyncProblemsContent
import com.taskrx.mobile.ui.sync.SyncProblemsState
import kotlin.test.Test
import kotlin.test.assertEquals
import org.junit.Rule
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

@RunWith(RobolectricTestRunner::class)
class SyncProblemsScreenTest {
    @get:Rule val compose = createComposeRule()

    @Test
    fun `shows pending count, last error, and Sync now invokes callback`() {
        var syncs = 0
        compose.setContent {
            SyncProblemsContent(
                SyncProblemsState(
                    pendingCount = 3,
                    lastError = "Relay HTTP 503",
                    badge = SyncBadge.Error,
                    loading = false,
                ),
                onSyncNow = { syncs++ },
            )
        }

        compose.onNodeWithText("3 encrypted events are waiting on this phone to sync.").assertExists()
        compose.onNodeWithText("Relay HTTP 503").assertExists()
        compose.onNodeWithText("Sync now").assertIsEnabled().performClick()
        assertEquals(1, syncs)
    }

    @Test
    fun `with nothing pending or failing it says Everything is synced`() {
        compose.setContent {
            SyncProblemsContent(SyncProblemsState(pendingCount = 0, lastError = null, loading = false), onSyncNow = {})
        }

        compose.onNodeWithText("Everything is synced").assertExists()
    }

    @Test
    fun `while syncing Sync now button is disabled`() {
        compose.setContent {
            SyncProblemsContent(
                SyncProblemsState(pendingCount = 1, lastError = "offline", loading = false, syncing = true),
                onSyncNow = {},
            )
        }

        compose.onNodeWithText("offline").assertExists()
        compose.onNodeWithText("Sync now").assertIsNotEnabled()
    }
}
