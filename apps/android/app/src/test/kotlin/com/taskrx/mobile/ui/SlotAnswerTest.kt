package com.taskrx.mobile.ui

import android.app.Application
import android.app.NotificationManager
import android.content.Intent
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.test.core.app.ApplicationProvider
import androidx.work.Configuration
import androidx.work.testing.SynchronousExecutor
import androidx.work.testing.WorkManagerTestInitHelper
import com.taskrx.core.batch.BatchAction
import com.taskrx.core.domain.DEFAULT_PROFILE_NAME
import com.taskrx.core.domain.InstanceStatus
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.dailyTimes
import com.taskrx.core.domain.onceTimes
import com.taskrx.core.notifications.NotificationSpec
import com.taskrx.core.notifications.Tier
import com.taskrx.core.spacing.batchGroupForReminder
import com.taskrx.mobile.DAY
import com.taskrx.mobile.Fixture
import com.taskrx.mobile.HOUR
import com.taskrx.mobile.USER
import com.taskrx.mobile.data.InstanceFilter
import com.taskrx.mobile.notifications.NotificationPoster
import com.taskrx.mobile.notifications.TapHandler
import com.taskrx.mobile.ui.answer.SlotAnswerState
import com.taskrx.mobile.ui.answer.SlotAnswerViewModel
import com.taskrx.mobile.ui.notices.ShareIntake
import java.time.Instant
import java.time.ZoneId
import kotlin.test.AfterTest
import kotlin.test.BeforeTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertIs
import kotlin.test.assertTrue
import kotlinx.coroutines.runBlocking
import org.junit.Rule
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.shadows.ShadowAlarmManager

private val NOW = Instant.parse("2026-08-06T09:05:00Z").toEpochMilli()
private val NINE = Instant.parse("2026-08-06T09:00:00Z").toEpochMilli()

@RunWith(RobolectricTestRunner::class)
class SlotAnswerTest {
    @get:Rule val compose = createComposeRule()

    private lateinit var fx: Fixture
    private lateinit var shareIntake: ShareIntake

    @BeforeTest
    fun setUp() {
        fx = Fixture(NOW)
        shareIntake = ShareIntake()
        val app = ApplicationProvider.getApplicationContext<Application>()
        WorkManagerTestInitHelper.initializeTestWorkManager(
            app,
            Configuration.Builder().setExecutor(SynchronousExecutor()).setTaskExecutor(SynchronousExecutor()).build(),
        )
        ShadowAlarmManager.setCanScheduleExactAlarms(true)
        fx.container.notifications.currentUser.set(USER)
    }

    @AfterTest
    fun tearDown() = fx.close()

    private fun awaitText(text: String, substring: Boolean = false) =
        compose.waitUntil(10_000) { compose.onAllNodesWithText(text, substring = substring).fetchSemanticsNodes().isNotEmpty() }

    @Test
    fun `SlotAnswerViewModel filters strictly by profile, scheduledTime, and spacing batchGroup`() =
        withUi(NOW) {
            reminder("a", ReminderKind.Medication, dailyTimes(listOf("09:00")), createdAt = NOW - 10 * DAY, name = "Alpha")
            reminder("b", ReminderKind.Medication, dailyTimes(listOf("09:00")), createdAt = NOW - 10 * DAY, name = "Beta")
            reminder("spaced", ReminderKind.Medication, dailyTimes(listOf("09:00")), createdAt = NOW - 10 * DAY, name = "Calcium")
            reminder("otherTime", ReminderKind.Medication, dailyTimes(listOf("13:00")), createdAt = NOW - 10 * DAY, name = "Later")
            reminder("task", ReminderKind.Task, onceTimes(NINE), createdAt = NOW - 10 * DAY, name = "Call pharmacy")
            container.profiles.create(USER, "Mom", id = "mom")
            reminder("momMed", ReminderKind.Medication, dailyTimes(listOf("09:00")), createdAt = NOW - 10 * DAY, name = "Mom Med") {
                it.copy(profileId = "mom")
            }
            val rule = container.spacingRules.upsert(USER, "self", "a", "spaced", minGapMinutes = 120, label = "Separate")
            val expectedGroupA = batchGroupForReminder("self", "a", listOf(rule))
            val expectedGroupSpaced = batchGroupForReminder("self", "spaced", listOf(rule))

            val vm = SlotAnswerViewModel(container, zone = { ZoneId.of("UTC") })
            vm.load("self", NINE, expectedGroupA).join()

            val loaded = assertIs<SlotAnswerState.Loaded>(vm.state.value)
            assertEquals(DEFAULT_PROFILE_NAME, loaded.profileName)
            assertEquals(listOf("a", "b"), loaded.rows.map { it.reminderId })

            // Verify querying `spaced`'s group (`"g1"`) returns only `spaced`.
            vm.load("self", NINE, expectedGroupSpaced).join()
            assertEquals(listOf("spaced"), assertIs<SlotAnswerState.Loaded>(vm.state.value).rows.map { it.reminderId })

            // Invalid link when scheduledTime is null.
            vm.load("self", null, null).join()
            assertIs<SlotAnswerState.InvalidLink>(vm.state.value)
        }

    @Test
    fun `answering individually shrinks shade card and answerAll clears remaining doses`() =
        withUi(NOW) {
            val app = ApplicationProvider.getApplicationContext<Application>()
            val manager = app.getSystemService(NotificationManager::class.java)
            for ((id, name) in listOf("a" to "Alpha", "b" to "Beta", "c" to "Gamma")) {
                reminder(id, ReminderKind.Medication, dailyTimes(listOf("09:00")), createdAt = NOW - 10 * DAY, name = name)
                NotificationPoster.post(app, NotificationSpec("$id-$NINE", Tier.Medication, NINE, name, "Time to take", id, NINE), now = NOW)
            }
            assertEquals(listOf("batch-$NINE"), manager.activeNotifications.map { it.tag })

            val vm = SlotAnswerViewModel(container, zone = { ZoneId.of("UTC") })
            vm.load("self", NINE, null).join()
            assertEquals(listOf("a", "b", "c"), assertIs<SlotAnswerState.Loaded>(vm.state.value).rows.map { it.reminderId })

            // Answer one individually -> shade shrinks to 2 doses in merged card.
            vm.answerOne("a", BatchAction.Take).join()
            assertEquals(listOf("batch-$NINE"), manager.activeNotifications.map { it.tag })
            assertEquals(
                "2 doses due",
                manager.activeNotifications.single().notification.extras.getString(android.app.Notification.EXTRA_TITLE),
            )

            // Answer second individually -> shade downgrades to solo card for c.
            vm.answerOne("b", BatchAction.Skip).join()
            assertEquals(listOf("c-$NINE"), manager.activeNotifications.map { it.tag })

            // Answer remaining via answerAll -> shade clears completely.
            vm.answerAll(BatchAction.Take).join()
            assertTrue(manager.activeNotifications.isEmpty())

            val instances = container.instances.list(InstanceFilter(USER)).associate { it.reminderId to it.status }
            assertEquals(
                mapOf(
                    "a" to InstanceStatus.Completed,
                    "b" to InstanceStatus.Skipped,
                    "c" to InstanceStatus.Completed,
                ),
                instances,
            )
        }

    @Test
    fun `batch notification tap navigates through AppShell to SlotAnswerScreen and supports single or batch actions`() {
        runBlocking {
            fx.reminder("a", ReminderKind.Medication, dailyTimes(listOf("09:00")), createdAt = NOW - 10 * DAY, name = "Alpha") {
                it.copy(dosage = "10mg")
            }
            fx.reminder("b", ReminderKind.Medication, dailyTimes(listOf("09:00")), createdAt = NOW - 10 * DAY, name = "Beta") {
                it.copy(dosage = "20mg")
            }
        }
        compose.setContent { TaskRxApp(fx.container, shareIntake = shareIntake) }
        awaitText("Alpha")

        fx.container.notifications.taps.handle(
            Intent(TapHandler.ACTION_BATCH)
                .putExtra(TapHandler.EXTRA_PROFILE_ID, "self")
                .putExtra(TapHandler.EXTRA_SCHEDULED_TIME, NINE.toString()),
        )

        awaitText("Doses due")
        awaitText("2 remaining")
        compose.onNodeWithText("Take all").assertExists()

        // Answer Alpha individually from the slot screen.
        compose.onNodeWithContentDescription("Take Alpha").performClick()
        awaitText("1 remaining")

        // Tapping Beta's card opens the full AnswerScreen for Beta.
        compose.onNodeWithText("Beta").performClick()
        awaitText("Answer a reminder")
        compose.onNodeWithText("Mark taken").performClick()
        awaitText("Recorded")
        compose.onNodeWithText("Done").performScrollTo().performClick()

        // Back on SlotAnswerScreen with 0 remaining and the All doses answered card.
        awaitText("All doses answered")
        compose.onNodeWithText("Done").performScrollTo().performClick()
        awaitText("TaskRx")
    }
}
