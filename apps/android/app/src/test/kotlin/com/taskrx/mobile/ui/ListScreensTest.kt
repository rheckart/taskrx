package com.taskrx.mobile.ui

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.isDialog
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import com.taskrx.core.adherence.AdherenceStats
import com.taskrx.core.adherence.DayAdherence
import com.taskrx.core.domain.InstanceStatus
import com.taskrx.core.domain.PhaseRule
import com.taskrx.core.domain.Reminder
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.ReminderPhase
import com.taskrx.core.domain.ScheduleTimes
import com.taskrx.core.domain.asNeededTimes
import com.taskrx.core.domain.createReminder
import com.taskrx.core.domain.createReminderInstance
import com.taskrx.core.domain.cycleTimes
import com.taskrx.core.domain.dailyTimes
import com.taskrx.core.domain.noneTimes
import com.taskrx.core.domain.onceTimes
import com.taskrx.core.domain.phasedTimes
import com.taskrx.core.refill.SupplyNeed
import com.taskrx.core.refill.projectRefill
import com.taskrx.mobile.adherence.AdherenceReading
import com.taskrx.mobile.refill.RefillRow
import com.taskrx.core.adherence.AdherencePeriod
import com.taskrx.mobile.ui.adherence.AdherenceContent
import com.taskrx.mobile.ui.adherence.AdherenceUiState
import com.taskrx.mobile.ui.backlog.BacklogActions
import com.taskrx.mobile.ui.backlog.BacklogContent
import com.taskrx.mobile.ui.backlog.BacklogEntry
import com.taskrx.mobile.ui.backlog.BacklogState
import com.taskrx.mobile.ui.history.HistoryContent
import com.taskrx.mobile.ui.history.HistoryItem
import com.taskrx.mobile.ui.history.HistoryState
import com.taskrx.mobile.ui.reminders.ReminderEntry
import com.taskrx.mobile.ui.reminders.RemindersActions
import com.taskrx.mobile.ui.reminders.RemindersContent
import com.taskrx.mobile.ui.reminders.RemindersState
import com.taskrx.mobile.ui.reminders.lastCompletedLine
import com.taskrx.mobile.ui.search.DrugMatch
import com.taskrx.mobile.ui.search.DrugSearchContent
import com.taskrx.mobile.ui.search.DrugSearchState
import com.taskrx.mobile.ui.search.SearchStatus
import com.taskrx.mobile.ui.supplies.SuppliesActions
import com.taskrx.mobile.ui.supplies.SuppliesContent
import com.taskrx.mobile.ui.supplies.SuppliesState
import com.taskrx.mobile.ui.supplies.SupplyDraft
import com.taskrx.mobile.ui.supplies.SupplyEditMode
import com.taskrx.mobile.ui.supplies.SupplySort
import java.time.Instant
import java.time.ZoneId
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import org.junit.Rule
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

private val NOW = Instant.parse("2026-08-13T08:00:00Z").toEpochMilli()
private const val HOUR = 3_600_000L

/** The list screens, over state they are handed. What each decides is tested at its ViewModel. */
// Tall, so a row with its editor open is on screen: a tap outside the window does nothing.
@Config(qualifiers = "w411dp-h2400dp")
@RunWith(RobolectricTestRunner::class)
class ListScreensTest {
    @get:Rule val compose = createComposeRule()

    private fun reminder(
        id: String = "r",
        name: String = "Metformin",
        kind: ReminderKind = ReminderKind.Medication,
        schedule: ScheduleTimes = dailyTimes(listOf("09:00")),
        dosage: String? = null,
        pills: Double? = null,
        perDose: Double? = null,
    ): Reminder =
        createReminder(id, "u", kind, name, NOW, NOW, dosage = dosage, schedule = schedule, pillsRemaining = pills, pillsPerDose = perDose, refillReminderDays = 7)

    private fun instance(status: InstanceStatus, at: Long = NOW - HOUR, kind: ReminderKind = ReminderKind.Medication, notes: String? = null) =
        createReminderInstance("i-$at", "r", "u", kind, at, NOW, NOW, status, completedAt = if (status == InstanceStatus.Completed) at else null, notes = notes)

    // ---- backlog ----

    private class BacklogCalls {
        val log = mutableListOf<String>()

        fun actions() =
            BacklogActions(
                onRefresh = { log += "refresh" },
                onComplete = { log += "complete:${it.name}" },
                onMoveToTimeline = { r, _ -> log += "move:${r.name}" },
            )
    }

    private fun backlog(state: BacklogState, calls: BacklogCalls = BacklogCalls()) {
        compose.setContent { TaskRxTheme { BacklogContent(state, calls.actions(), now = { NOW }) } }
    }

    @Test
    fun `an empty Backlog says what it is for`() {
        backlog(BacklogState(loading = false))

        compose.onNodeWithText("Nothing in your backlog").assertExists()
        compose.onNodeWithText("Anything you add without a time waits here until you get to it.").assertExists()
    }

    @Test
    fun `a Backlog row is completed in the Kind's own word`() {
        val calls = BacklogCalls()
        val med = reminder("m", "Ibuprofen", schedule = noneTimes())
        val task = reminder("t", "Sort the garage", ReminderKind.Task, noneTimes())
        backlog(BacklogState(entries = listOf(BacklogEntry(med, null), BacklogEntry(task, null)), loading = false), calls)

        compose.onNodeWithText("Taken").assertExists()
        compose.onNodeWithText("Done").assertExists()
        compose.onNodeWithContentDescription("Complete Ibuprofen").performClick()
        compose.onNodeWithContentDescription("Complete Sort the garage").performClick()

        assertEquals(listOf("complete:Ibuprofen", "complete:Sort the garage"), calls.log)
    }

    @Test
    fun `a Backlog row says when it was last done, or nothing`() {
        val done = reminder("m", "Ibuprofen", schedule = noneTimes())
        backlog(
            BacklogState(
                entries = listOf(BacklogEntry(done, instance(InstanceStatus.Completed)), BacklogEntry(reminder("t", "Garage", ReminderKind.Task, noneTimes()), null)),
                loading = false,
            ),
        )

        assertEquals(1, compose.onAllNodesWithText("Last done", substring = true).fetchSemanticsNodes().size)
        compose.onNodeWithText("Task").assertExists()
    }

    @Test
    fun `giving a Backlog row a time opens an editor, and moving needs a usable time`() {
        val calls = BacklogCalls()
        val med = reminder("m", "Ibuprofen", schedule = noneTimes())
        backlog(BacklogState(entries = listOf(BacklogEntry(med, null)), loading = false), calls)

        compose.onAllNodesWithText("Move to timeline").assertCountEquals(0)
        compose.onNodeWithContentDescription("Give Ibuprofen a time").performClick()
        compose.onNodeWithText("Move to timeline").assertIsEnabled().performClick()

        assertEquals(listOf("move:Ibuprofen"), calls.log)
        compose.onAllNodesWithText("Move to timeline").assertCountEquals(0)
    }

    @Test
    fun `choosing no time at all leaves nothing to move`() {
        val med = reminder("m", "Ibuprofen", schedule = noneTimes())
        backlog(BacklogState(entries = listOf(BacklogEntry(med, null)), loading = false))

        compose.onNodeWithContentDescription("Give Ibuprofen a time").performClick()
        compose.onNodeWithText("No time").performClick()

        compose.onNodeWithText("Move to timeline").assertIsNotEnabled()
    }

    @Test
    fun `a row with a write in flight cannot be completed again`() {
        val med = reminder("m", "Ibuprofen", schedule = noneTimes())
        backlog(BacklogState(entries = listOf(BacklogEntry(med, null)), loading = false, busy = setOf("m")))

        compose.onNodeWithContentDescription("Complete Ibuprofen").assertIsNotEnabled()
    }

    @Test
    fun `a failed Backlog can be retried`() {
        val calls = BacklogCalls()
        backlog(BacklogState(loading = false, error = "disk full"), calls)

        compose.onNodeWithText("Failed to load: disk full").assertExists()
        compose.onNodeWithText("Try again").performClick()

        assertEquals(listOf("refresh"), calls.log)
    }

    @Test
    fun `while the Backlog loads there is a placeholder`() {
        backlog(BacklogState(entries = listOf(BacklogEntry(reminder(), null)), loading = true))

        compose.onNodeWithContentDescription("Loading your backlog").assertExists()
        compose.onAllNodesWithText("Metformin").assertCountEquals(0)
    }

    // ---- history ----

    private fun history(state: HistoryState, now: Long = NOW) {
        compose.setContent { TaskRxTheme { HistoryContent(state, onRefresh = {}, now = now) } }
    }

    @Test
    fun `history groups by day and reads each Kind in its own word`() {
        history(
            HistoryState(
                items =
                    listOf(
                        HistoryItem(instance(InstanceStatus.Completed, NOW - HOUR), "Metformin", "500mg"),
                        HistoryItem(instance(InstanceStatus.Completed, NOW - 2 * HOUR, ReminderKind.Task), "Call pharmacy", null),
                        HistoryItem(instance(InstanceStatus.Missed, NOW - 30 * HOUR, notes = "felt sick"), "Metformin", null),
                    ),
                loading = false,
            ),
        )

        compose.onNodeWithText("TODAY").assertExists()
        compose.onNodeWithText("YESTERDAY").assertExists()
        compose.onNodeWithText("500mg").assertExists()
        compose.onNodeWithText("Taken").assertExists()
        compose.onNodeWithText("Done").assertExists()
        compose.onNodeWithText("Missed").assertExists()
        compose.onNodeWithText("felt sick").assertExists()
        compose.onNodeWithText("Taken:", substring = true).assertExists()
        compose.onNodeWithText("Done:", substring = true).assertExists()
    }

    @Test
    fun `an empty history says what lands in it`() {
        history(HistoryState(loading = false))

        compose.onNodeWithText("Nothing recorded yet").assertExists()
    }

    // ---- reminders ----

    private class ReminderCalls {
        val log = mutableListOf<String>()

        fun actions() =
            RemindersActions(
                onRefresh = { log += "refresh" },
                onEdit = { log += "edit:${it.name}" },
                onStop = { log += "stop:${it.name}" },
                onPause = { r, c -> log += "pause:${r.name}:${c.from}:${c.until}" },
                onResume = { log += "resume:${it.name}" },
                onSearchDrug = { log += "search" },
            )
    }

    private fun reminders(state: RemindersState, calls: ReminderCalls = ReminderCalls()) {
        compose.setContent { TaskRxTheme { RemindersContent(state, calls.actions()) } }
    }

    @Test
    fun `a reminder row says its Kind, its Schedule and when it was last done`() {
        val med = reminder("m", "Metformin", dosage = "500mg")
        val entries = listOf(ReminderEntry(med, instance(InstanceStatus.Completed)), ReminderEntry(reminder("t", "Call", ReminderKind.Task, noneTimes()), null))
        reminders(RemindersState(entries = entries, loading = false))

        compose.onNodeWithText("Medication · Daily at 09:00").assertExists()
        compose.onAllNodesWithText("Task · In your backlog — no time set").assertCountEquals(0)
        compose.onNodeWithText("Tasks").performClick()
        // Tasks defaults to Recurring, so the Backlog task is behind the Backlog filter chip.
        compose.onNodeWithText("No recurring tasks").assertExists()
        compose.onNodeWithText("Backlog (1)").performClick()
        compose.onNodeWithText("Task · In your backlog — no time set").assertExists()
        compose.onNodeWithText("Last done: Never").assertExists()
        assertTrue(lastCompletedLine(entries[0]).startsWith("Last taken: "))
        assertEquals("Last done: Never", lastCompletedLine(entries[1]))
    }

    @Test
    fun `tasks tab hides one-time tasks by default and lets the user filter by schedule`() {
        val now = Instant.parse("2026-08-06T12:00:00Z").toEpochMilli()
        val entries =
            listOf(
                ReminderEntry(reminder("m1", "Metformin", ReminderKind.Medication, dailyTimes(listOf("09:00"))), null),
                ReminderEntry(reminder("m2", "Ibuprofen", ReminderKind.Medication, asNeededTimes(240)), null),
                ReminderEntry(reminder("t_rec", "Water plants", ReminderKind.Task, dailyTimes(listOf("10:00"))), null),
                ReminderEntry(reminder("t_bl", "Call pharmacy", ReminderKind.Task, noneTimes()), null),
                ReminderEntry(reminder("t_once_1", "Pick up package", ReminderKind.Task, onceTimes(now + 3_600_000)), null),
                ReminderEntry(reminder("t_once_2", "Past errand", ReminderKind.Task, onceTimes(now - 3_600_000)), null),
            )
        compose.setContent { TaskRxTheme { RemindersContent(RemindersState(entries = entries, loading = false), ReminderCalls().actions(), now = { now }) } }

        // Medications defaults to All and can filter to As needed.
        compose.onNodeWithText("Metformin").assertExists()
        compose.onNodeWithText("Ibuprofen").assertExists()
        compose.onNodeWithText("As needed (1)").performClick()
        compose.onAllNodesWithText("Metformin").assertCountEquals(0)
        compose.onNodeWithText("Ibuprofen").assertExists()

        // Tasks defaults to Recurring -> hides one-time and backlog tasks.
        compose.onNodeWithText("Tasks").performClick()
        compose.onNodeWithText("Water plants").assertExists()
        compose.onAllNodesWithText("Call pharmacy").assertCountEquals(0)
        compose.onAllNodesWithText("Pick up package").assertCountEquals(0)
        compose.onAllNodesWithText("Past errand").assertCountEquals(0)

        // Switching to One-time shows only the one-time tasks.
        compose.onNodeWithText("One-time (2)").performClick()
        compose.onAllNodesWithText("Water plants").assertCountEquals(0)
        compose.onNodeWithText("Pick up package").assertExists()
        compose.onNodeWithText("Past errand").assertExists()

        // Switching to All shows every task.
        compose.onNodeWithText("All (4)").performClick()
        compose.onNodeWithText("Water plants").assertExists()
        compose.onNodeWithText("Call pharmacy").assertExists()
        compose.onNodeWithText("Pick up package").assertExists()
    }

    @Test
    fun `stopping asks first, and keeping it stops nothing`() {
        val calls = ReminderCalls()
        reminders(RemindersState(entries = listOf(ReminderEntry(reminder(), null)), loading = false), calls)

        compose.onNodeWithContentDescription("Stop Metformin").performClick()
        compose.onNodeWithText("Stop Metformin?").assertExists()
        compose.onNodeWithText("Keep it").performClick()
        compose.onAllNodesWithText("Stop Metformin?").assertCountEquals(0)
        assertEquals(emptyList(), calls.log)

        compose.onNodeWithContentDescription("Stop Metformin").performClick()
        compose.onNode(hasText("Stop") and hasAnyAncestor(isDialog())).performClick()
        assertEquals(listOf("stop:Metformin"), calls.log)
    }

    @Test
    fun `a row can be edited, and drug search is reachable even from an empty list`() {
        val calls = ReminderCalls()
        reminders(RemindersState(entries = listOf(ReminderEntry(reminder(), null)), loading = false), calls)

        compose.onNodeWithContentDescription("Edit Metformin").performClick()
        compose.onNodeWithText("+ Find a medication").performClick()

        assertEquals(listOf("edit:Metformin", "search"), calls.log)
    }

    @Test
    fun `an empty reminder list says where to add one`() {
        reminders(RemindersState(loading = false))

        compose.onNodeWithText("No medications yet").assertExists()
        compose.onNodeWithText("+ Find a medication").assertExists()
        compose.onNodeWithText("Tasks").performClick()
        compose.onNodeWithText("No tasks yet").assertExists()
        compose.onAllNodesWithText("+ Find a medication").assertCountEquals(0)
    }

    @Test
    fun `a finished phased reminder shows Course completed and Stop without Pause or Resume`() {
        val taper = reminder("taper", "Prednisone", ReminderKind.Medication, phasedTimes("2026-08-01", listOf(PhaseRule(3, listOf("09:00")))))
        val entries = listOf(ReminderEntry(taper, null, phase = ReminderPhase.CourseCompleted))
        reminders(RemindersState(entries = entries, loading = false))

        compose.onNodeWithText("Course completed").assertExists()
        compose.onNodeWithContentDescription("Stop Prednisone").assertExists()
        compose.onAllNodesWithText("Pause").assertCountEquals(0)
        compose.onAllNodesWithText("Resume").assertCountEquals(0)
    }

    @Test
    fun `cycle and phased tasks appear under the Recurring filter`() {
        val entries =
            listOf(
                ReminderEntry(reminder("c", "Cycle chore", ReminderKind.Task, cycleTimes("2026-08-01", 2, 1, listOf("09:00"))), null),
                ReminderEntry(reminder("p", "Phased chore", ReminderKind.Task, phasedTimes("2026-08-01", listOf(PhaseRule(3, listOf("09:00"))))), null),
            )
        reminders(RemindersState(entries = entries, loading = false))

        compose.onNodeWithText("Tasks").performClick()
        compose.onNodeWithText("Cycle chore").assertExists()
        compose.onNodeWithText("Phased chore").assertExists()
    }

    // ---- adherence ----

    private fun adherence(state: AdherenceUiState) {
        compose.setContent { TaskRxTheme { AdherenceContent(state, onRefresh = {}) } }
    }

    private fun reading(stats: AdherenceStats) = AdherenceReading(stats, AdherencePeriod(0, 1))

    @Test
    fun `the headline is the percentage with the count beside it, in the wording the glossary allows`() {
        val days =
            listOf(
                DayAdherence("2026-08-10", 3, 4, 75.0),
                DayAdherence("2026-08-11", 0, 0, 0.0),
                DayAdherence("2026-08-12", 0, 2, 0.0),
                DayAdherence("2026-08-13", 2, 2, 100.0),
            )
        adherence(AdherenceUiState(reading(AdherenceStats(62.5, 5, 2, 1, 0, 8, days)), loading = false))

        compose.onNodeWithText("LAST 7 DAYS").assertExists()
        compose.onNodeWithText("63%").assertExists()
        compose.onNodeWithText("5 of 8 taken").assertExists()
        compose.onNodeWithText("Taken").assertExists()
        compose.onNodeWithText("Missed").assertExists()
        compose.onNodeWithText("Skipped").assertExists()
        compose.onNodeWithText("Snoozed").assertExists()
        compose.onNodeWithText("DAY BY DAY").assertExists()
    }

    @Test
    fun `a day with nothing due says so and does not show 0 percent`() {
        val days = listOf(DayAdherence("2026-08-11", 0, 0, 0.0), DayAdherence("2026-08-12", 1, 1, 100.0))
        adherence(AdherenceUiState(reading(AdherenceStats(100.0, 1, 0, 0, 0, 1, days)), loading = false))

        compose.onNodeWithText("None recorded").assertExists()
        compose.onAllNodesWithText("0%").assertCountEquals(0)
        compose.onNodeWithText("1/1").assertExists()
        // The headline and the full day both read 100%.
        compose.onAllNodesWithText("100%").assertCountEquals(2)
    }

    @Test
    fun `a snooze is explained only when there was one`() {
        val none = AdherenceStats(100.0, 1, 0, 0, 0, 1, listOf(DayAdherence("2026-08-12", 1, 1, 100.0)))
        adherence(AdherenceUiState(reading(none), loading = false))
        compose.onAllNodesWithText("snooze", substring = true).assertCountEquals(0)
    }

    @Test
    fun `a snooze that lowered the figure is named`() {
        val one = AdherenceStats(50.0, 1, 0, 0, 1, 2, listOf(DayAdherence("2026-08-12", 1, 2, 50.0)))
        adherence(AdherenceUiState(reading(one), loading = false))
        compose.onNodeWithText("1 snooze counts against the figure — a medication put off is one not yet taken.").assertExists()
    }

    @Test
    fun `a week with nothing due is not shown as zero`() {
        adherence(AdherenceUiState(reading(AdherenceStats(0.0, 0, 0, 0, 0, 0, emptyList())), loading = false))

        compose.onNodeWithText("Nothing to report yet").assertExists()
        compose.onAllNodesWithText("0%").assertCountEquals(0)
    }

    @Test
    fun `a failed read shows the failure and not a figure`() {
        adherence(AdherenceUiState(loading = false, error = "sweep failed"))

        compose.onNodeWithText("Failed to load: sweep failed").assertExists()
        compose.onAllNodesWithText("%", substring = true).assertCountEquals(0)
    }

    // ---- supplies ----

    private class SupplyCalls {
        val log = mutableListOf<String>()
        var refilled: Pair<String, Double>? = null
        var saved: SupplyDraft? = null
        var recorded: Triple<String, Int, Int>? = null
        var recordedUnits: Double? = null

        fun actions() =
            SuppliesActions(
                onRefresh = { log += "refresh" },
                onSort = { log += "sort:${it.label}" },
                onEdit = { id, mode -> log += "edit:$id:${mode.name}" },
                onEditMode = { mode -> log += "mode:${mode.name}" },
                onCancelEdit = { log += "cancel" },
                onCollectRefill = { id, added ->
                    log += "refill:$id"
                    refilled = id to added
                },
                onSave = { id, draft ->
                    log += "save:$id"
                    saved = draft
                },
                onOpenBacklog = { log += "backlog" },
                onRecordDose = { medication, hour, minute, units ->
                    recorded = Triple(medication.id, hour, minute)
                    recordedUnits = units
                },
                onEditMedication = { log += "editMedication:${it.name}" },
                onTogglePacking = { log += "togglePacking" },
                onPackingDays = { log += "packingDays:$it" },
            )
    }

    private fun supplies(state: SuppliesState, calls: SupplyCalls = SupplyCalls()) {
        compose.setContent { TaskRxTheme { SuppliesContent(state, calls.actions(), now = { NOW }) } }
    }

    private fun row(med: Reminder) = RefillRow(med, projectRefill(med, NOW, ZoneId.of("UTC")))

    @Test
    fun `a tracked supply shows how long it lasts and its working`() {
        val med = reminder("m", "Atorvastatin", pills = 12.0, perDose = 1.0)
        supplies(SuppliesState(rows = listOf(row(med)), loading = false))

        compose.onNodeWithText("12 days left").assertExists()
        compose.onNodeWithText("enough for 12 more", substring = true).assertExists()
        compose.onAllNodesWithText("Reorder now").assertCountEquals(0)
        compose.onAllNodesWithText("Out of stock").assertCountEquals(0)
    }

    @Test
    fun `a medication can be edited from its supply row, apart from collecting a refill`() {
        val calls = SupplyCalls()
        supplies(SuppliesState(rows = listOf(row(reminder("m", "Atorvastatin", pills = 12.0, perDose = 1.0))), loading = false), calls)

        compose.onNodeWithContentDescription("Edit Atorvastatin").performClick()

        assertEquals(listOf("editMedication:Atorvastatin"), calls.log)
    }

    @Test
    fun `a supply nobody recorded has no number and says what is missing`() {
        val noSupply = reminder("a", "A", pills = null, perDose = 1.0)
        val noDose = reminder("b", "B", pills = 10.0, perDose = null)
        supplies(SuppliesState(rows = listOf(row(noSupply), row(noDose)), loading = false))

        compose.onAllNodesWithText("Supply not tracked").assertCountEquals(2)
        compose.onNodeWithText("Add how many you have to see how long it lasts.").assertExists()
        compose.onNodeWithText("Add how many you take at a time to see how long it lasts.").assertExists()
        compose.onAllNodesWithText("0 days", substring = true).assertCountEquals(0)
    }

    @Test
    fun `supplies are sorted by name unless told otherwise, ignoring case`() {
        val rows = listOf(row(reminder("c", "cetirizine", pills = 1.0, perDose = 1.0)), row(reminder("a", "Atorvastatin", pills = 90.0, perDose = 1.0)), row(reminder("b", "Bupropion", pills = 30.0, perDose = 1.0)))

        assertEquals(listOf("Atorvastatin", "Bupropion", "cetirizine"), SuppliesState(rows = rows).sortedRows.map { it.medication.name })
    }

    @Test
    fun `sorting by pills left puts the fewest first and an unrecorded count last`() {
        val rows =
            listOf(
                row(reminder("a", "Alpha", pills = 90.0, perDose = 1.0)),
                row(reminder("b", "Beta", pills = null, perDose = 1.0)),
                row(reminder("c", "Gamma", pills = 4.0, perDose = 1.0)),
                row(reminder("d", "Delta", pills = 0.0, perDose = 1.0)),
            )

        val sorted = SuppliesState(rows = rows, sort = SupplySort.PillsLeft).sortedRows

        assertEquals(listOf("Delta", "Gamma", "Alpha", "Beta"), sorted.map { it.medication.name })
    }

    @Test
    fun `sorting by days left puts the soonest to run out first, and ties fall back to the name`() {
        val rows =
            listOf(
                row(reminder("a", "Zinc", pills = 10.0, perDose = 1.0)),
                row(reminder("b", "Untracked", pills = null, perDose = 1.0)),
                row(reminder("c", "Aspirin", pills = 10.0, perDose = 1.0)),
                row(reminder("d", "Iron", pills = 2.0, perDose = 1.0)),
            )

        val sorted = SuppliesState(rows = rows, sort = SupplySort.DaysLeft).sortedRows

        assertEquals(listOf("Iron", "Aspirin", "Zinc", "Untracked"), sorted.map { it.medication.name })
    }

    @Test
    fun `the sort chips choose the order`() {
        val calls = SupplyCalls()
        supplies(SuppliesState(rows = listOf(row(reminder("m", "Atorvastatin", pills = 12.0, perDose = 1.0))), loading = false), calls)

        compose.onNodeWithText("Pills left").performClick()
        compose.onNodeWithText("Days left").performClick()

        assertEquals(listOf("sort:Pills left", "sort:Days left"), calls.log)
    }

    @Test
    fun `a supply about to run out is badged, and an empty one says out of stock`() {
        val soon = reminder("a", "Soon", pills = 3.0, perDose = 1.0)
        val empty = reminder("b", "Empty", pills = 0.0, perDose = 1.0)
        supplies(SuppliesState(rows = listOf(row(soon), row(empty)), loading = false))

        compose.onNodeWithText("Reorder now").assertExists()
        compose.onNodeWithText("Out of stock").assertExists()
    }

    @Test
    fun `what the pass did to the Backlog is said, both ways`() {
        val calls = SupplyCalls()
        supplies(SuppliesState(raised = listOf("Refill A"), retired = listOf("Refill B", "Refill C"), loading = false), calls)

        compose.onNodeWithText("Added \"Refill A\" to your backlog.").assertExists()
        compose.onNodeWithText("Cleared 2 reminders you no longer need.").assertExists()
        compose.onNodeWithText("Open the backlog").performClick()
        assertEquals(listOf("backlog"), calls.log)
    }

    @Test
    fun `plurals and the single clearing read right`() {
        supplies(SuppliesState(raised = listOf("A", "B"), retired = listOf("Refill C"), loading = false))

        compose.onNodeWithText("Added 2 reminders to your backlog.").assertExists()
        compose.onNodeWithText("Cleared \"Refill C\" — you have enough now.").assertExists()
    }

    @Test
    fun `no medications says supplies are a medication thing`() {
        supplies(SuppliesState(loading = false))

        compose.onNodeWithText("No medications yet").assertExists()
        compose.onNodeWithText("Supplies are a medication thing — a task has nothing to run out of.").assertExists()
    }

    @Test
    fun `supply details mode opens with the default said out loud, and saves what was typed`() {
        val calls = SupplyCalls()
        val med = reminder("m", "Atorvastatin", pills = 3.0, perDose = 1.0)
        supplies(SuppliesState(rows = listOf(row(med)), editingId = "m", editMode = SupplyEditMode.Details, loading = false), calls)

        compose.onNodeWithText("Blank means 7 days.").assertExists()
        compose.onNodeWithText("Save").performClick()

        assertEquals(listOf("save:m"), calls.log)
        assertEquals(SupplyDraft(3.0, 1.0, 7), calls.saved)
    }

    @Test
    fun `a negative number of days is saved as none`() {
        val calls = SupplyCalls()
        val med = reminder("m", "Atorvastatin", pills = 3.0, perDose = 1.0)
        supplies(SuppliesState(rows = listOf(row(med)), editingId = "m", editMode = SupplyEditMode.Details, loading = false), calls)

        compose.onNode(hasText("7") and hasSetTextAction()).performTextReplacement("-3")
        compose.onNodeWithText("Save").performClick()

        assertEquals(SupplyDraft(3.0, 1.0, 0), calls.saved)
    }

    @Test
    fun `the editor can be cancelled, and is offered as a button when closed`() {
        val calls = SupplyCalls()
        val med = reminder("m", "Atorvastatin", pills = 3.0, perDose = 1.0)
        supplies(SuppliesState(rows = listOf(row(med)), editingId = "m", loading = false), calls)
        compose.onNodeWithText("Cancel").performClick()
        assertEquals(listOf("cancel"), calls.log)
    }

    @Test
    fun `a closed row offers I collected a refill`() {
        val calls = SupplyCalls()
        val med = reminder("m", "Atorvastatin", pills = 3.0, perDose = 1.0)
        supplies(SuppliesState(rows = listOf(row(med)), loading = false), calls)

        compose.onNodeWithText("I collected a refill").performClick()

        assertEquals(listOf("edit:m:Refill"), calls.log)
        compose.onAllNodesWithText("Blank means", substring = true).assertCountEquals(0)
    }

    @Test
    fun `a closed row without a dose size offers Set up supply and opens Details`() {
        val calls = SupplyCalls()
        val med = reminder("m", "Atorvastatin", pills = 3.0, perDose = null)
        supplies(SuppliesState(rows = listOf(row(med)), loading = false), calls)

        compose.onNodeWithText("Set up supply").performClick()

        assertEquals(listOf("edit:m:Details"), calls.log)
    }

    @Test
    fun `refill mode shows current supply, calculates the new total live, and submits the received amount`() {
        val calls = SupplyCalls()
        val med = reminder("m", "Atorvastatin", pills = 3.0, perDose = 1.0)
        supplies(SuppliesState(rows = listOf(row(med)), editingId = "m", editMode = SupplyEditMode.Refill, loading = false), calls)

        compose.onNodeWithText("Currently on hand: 3").assertExists()
        compose.onNodeWithText("Add refill").assertIsNotEnabled()

        compose.onNode(hasSetTextAction()).performTextReplacement("30")
        compose.onNodeWithText("3 + 30 = 33 remaining").assertExists()
        compose.onNodeWithText("33 days left", substring = true).assertExists()
        compose.onNodeWithText("Add refill").assertIsEnabled().performClick()

        assertEquals(listOf("refill:m"), calls.log)
        assertEquals("m" to 30.0, calls.refilled)
    }

    @Test
    fun `quick refill preset chips fill the amount and preview the new total`() {
        val calls = SupplyCalls()
        val med = reminder("m", "Atorvastatin", pills = 4.0, perDose = 1.0)
        supplies(SuppliesState(rows = listOf(row(med)), editingId = "m", editMode = SupplyEditMode.Refill, loading = false), calls)

        compose.onNodeWithText("+60").performClick()
        compose.onNodeWithText("4 + 60 = 64 remaining").assertExists()
        compose.onNodeWithText("Add refill").assertIsEnabled().performClick()

        assertEquals("m" to 60.0, calls.refilled)
    }

    @Test
    fun `refill mode rejects zero or negative input and disables Add refill`() {
        val med = reminder("m", "Atorvastatin", pills = 3.0, perDose = 1.0)
        supplies(SuppliesState(rows = listOf(row(med)), editingId = "m", editMode = SupplyEditMode.Refill, loading = false))

        compose.onNode(hasSetTextAction()).performTextReplacement("0")
        compose.onNodeWithText("Enter an amount greater than 0.").assertExists()
        compose.onNodeWithText("Add refill").assertIsNotEnabled()

        compose.onNode(hasSetTextAction()).performTextReplacement("-5")
        compose.onNodeWithText("Enter an amount greater than 0.").assertExists()
        compose.onNodeWithText("Add refill").assertIsNotEnabled()
    }

    @Test
    fun `switching from Refill to Supply details dispatches mode change`() {
        val calls = SupplyCalls()
        val med = reminder("m", "Atorvastatin", pills = 3.0, perDose = 1.0)
        supplies(SuppliesState(rows = listOf(row(med)), editingId = "m", editMode = SupplyEditMode.Refill, loading = false), calls)

        compose.onNodeWithText("Supply details").performClick()

        assertEquals(listOf("mode:Details"), calls.log)
    }

    @Test
    fun `a closed row offers to record a dose, which asks when and then reports the time`() {
        val calls = SupplyCalls()
        val med = reminder("m", "Atorvastatin", pills = 3.0, perDose = 1.0)
        supplies(SuppliesState(rows = listOf(row(med)), loading = false), calls)

        compose.onNodeWithText("Record a dose").performClick()
        compose.onNodeWithText("Record Atorvastatin").assertExists()
        compose.onNodeWithText("Record").performClick()

        assertEquals(Triple("m", 8, 0), calls.recorded)
    }

    @Test
    fun `cancelling the dose dialog records nothing`() {
        val calls = SupplyCalls()
        val med = reminder("m", "Atorvastatin", pills = 3.0, perDose = 1.0)
        supplies(SuppliesState(rows = listOf(row(med)), loading = false), calls)

        compose.onNodeWithText("Record a dose").performClick()
        compose.onNodeWithText("Cancel").performClick()

        assertNull(calls.recorded)
        compose.onAllNodesWithText("Record Atorvastatin").assertCountEquals(0)
    }

    @Test
    fun `an open editor has no record button, so there is one thing to do at a time`() {
        val med = reminder("m", "Atorvastatin", pills = 3.0, perDose = 1.0)
        supplies(SuppliesState(rows = listOf(row(med)), editingId = "m", loading = false))

        compose.onAllNodesWithText("Record a dose").assertCountEquals(0)
    }

    @Test
    fun `pack for trip panel shows presets, custom days validation, and supply need statuses`() {
        val med = reminder("m", "Atorvastatin", pills = 3.0, perDose = 1.0)
        val closedCalls = SupplyCalls()
        val openCalls = SupplyCalls()
        var state by mutableStateOf(SuppliesState(rows = listOf(row(med)), loading = false))
        var activeCalls by mutableStateOf(closedCalls)
        compose.setContent { TaskRxTheme { SuppliesContent(state, activeCalls.actions(), now = { NOW }) } }

        compose.onNodeWithText("Pack for trip").performClick()
        assertEquals(listOf("togglePacking"), closedCalls.log)

        val needs =
            listOf(
                SupplyNeed("m1", "Metformin", "500mg", 7L, 14.0, 20.0, 0.0),
                SupplyNeed("m2", "Atorvastatin", null, 7L, 7.0, 3.0, 4.0),
                SupplyNeed("m3", "Zinc", null, 3L, 3.0, null, null),
            )
        activeCalls = openCalls
        state =
            SuppliesState(
                rows = listOf(row(med)),
                packingOpen = true,
                packingDaysText = "7",
                packingNeeds = needs,
                loading = false,
            )

        compose.onNodeWithText("Plan supply").assertExists()
        compose.onNodeWithText("7 days").assertExists()
        compose.onNodeWithText("14 days").performClick()
        assertEquals(listOf("packingDays:14"), openCalls.log)
        compose.onNodeWithText("7 occurrences · 14 units needed").assertExists()
        compose.onNodeWithText("On hand: 20 · Enough on hand").assertExists()
        compose.onNodeWithText("7 occurrences · 7 units needed").assertExists()
        compose.onNodeWithText("On hand: 3 · Short by 4").assertExists()
        compose.onNodeWithText("3 occurrences · 3 units needed").assertExists()
        compose.onNodeWithText("Supply not tracked").assertExists()

        state =
            SuppliesState(
                rows = listOf(row(med)),
                packingOpen = true,
                packingDaysText = "0",
                packingNeeds = emptyList(),
                loading = false,
            )
        compose.onNodeWithText("Enter between 1 and 3650 days.").assertExists()
    }

    @Test
    fun `dose dialog from supplies accepts a custom Units taken value`() {
        val calls = SupplyCalls()
        val med = reminder("m", "Atorvastatin", pills = 10.0, perDose = 1.0)
        supplies(SuppliesState(rows = listOf(row(med)), loading = false), calls)

        compose.onNodeWithText("Record a dose").performClick()
        compose.onNode(hasText("Units taken") and hasSetTextAction()).performTextReplacement("2.5")
        compose.onNodeWithText("Record").performClick()

        assertEquals(Triple("m", 8, 0), calls.recorded)
        assertEquals(2.5, calls.recordedUnits)
    }

    // ---- drug search ----

    private class SearchCalls {
        val log = mutableListOf<String>()
    }

    private fun search(state: DrugSearchState, calls: SearchCalls = SearchCalls()) {
        compose.setContent { TaskRxTheme { DrugSearchContent(state, onQuery = { calls.log += "q:$it" }, onPick = { calls.log += "pick:${it.rxcui}" }) } }
    }

    @Test
    fun `search starts with a prompt`() {
        search(DrugSearchState())
        compose.onNodeWithText("Type a drug name to search RxNorm.").assertExists()
    }

    @Test
    fun `search offline says it needs a connection and points to typing the name`() {
        search(DrugSearchState("met", SearchStatus.Unavailable))

        compose.onNodeWithText("Drug search is not available offline").assertExists()
        compose.onNodeWithText("It looks names up on a server. You can still add a medication by typing its name.").assertExists()
    }

    @Test
    fun `search results can be picked, and an empty result says no matches`() {
        val calls = SearchCalls()
        search(DrugSearchState("met", SearchStatus.Done(listOf(DrugMatch("6809", "metformin")))), calls)
        compose.onNodeWithText("metformin").performClick()
        compose.onNodeWithText("RxCUI 6809").assertExists()
        assertEquals(listOf("pick:6809"), calls.log)
    }

    @Test
    fun `search with nothing found, searching, or failing`() {
        search(DrugSearchState("zzz", SearchStatus.Done(emptyList())))
        compose.onNodeWithText("No matches for “zzz”.").assertExists()
    }

    @Test
    fun `a failed search shows its message`() {
        search(DrugSearchState("met", SearchStatus.Failed("timeout")))
        compose.onNodeWithText("Search failed: timeout").assertExists()
    }

    @Test
    fun `typing reaches the caller`() {
        val calls = SearchCalls()
        search(DrugSearchState(), calls)
        compose.onNodeWithText("Drug name").performTextInput("m")
        assertNotNull(calls.log.firstOrNull { it.startsWith("q:") })
    }

    @Test
    fun `a search in flight shows no stale rows`() {
        search(DrugSearchState("met", SearchStatus.Searching))
        compose.onAllNodesWithText("No matches", substring = true).assertCountEquals(0)
        compose.onAllNodesWithText("Type a drug name", substring = true).assertCountEquals(0)
    }
}
