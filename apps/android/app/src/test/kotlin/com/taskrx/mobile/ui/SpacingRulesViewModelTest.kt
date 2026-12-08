package com.taskrx.mobile.ui

import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.dailyTimes
import com.taskrx.mobile.USER
import com.taskrx.mobile.ui.spacing.SpacingRulesViewModel
import java.time.Instant
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

private val NOW = Instant.parse("2026-08-06T08:00:00Z").toEpochMilli()

@RunWith(RobolectricTestRunner::class)
class SpacingRulesViewModelTest {
    @Test
    fun `creates, edits, deletes, and profile-scopes spacing rules`() =
        withUi(NOW) {
            reminder("a", ReminderKind.Medication, dailyTimes(listOf("09:00")), name = "Levothyroxine")
            reminder("b", ReminderKind.Medication, dailyTimes(listOf("09:00")), name = "Calcium")
            container.profiles.create(USER, "Mom", id = "mom")
            reminder("m1", ReminderKind.Medication, dailyTimes(listOf("09:00")), name = "Mom Med 1") { it.copy(profileId = "mom") }
            reminder("m2", ReminderKind.Medication, dailyTimes(listOf("09:00")), name = "Mom Med 2") { it.copy(profileId = "mom") }

            val vm = SpacingRulesViewModel(container)
            vm.refresh().join()
            assertEquals(listOf("b", "a"), vm.state.value.reminders.map { it.id })
            assertTrue(vm.state.value.rules.isEmpty())

            vm.startAdd()
            assertTrue(vm.state.value.adding)
            vm.setReminderA("a")
            vm.setReminderB("b")
            vm.setMinGapMinutesText("0")
            assertFalse(vm.state.value.canSave)
            vm.setMinGapMinutesText("240")
            vm.setLabel("4h apart")
            assertTrue(vm.state.value.canSave)

            vm.save().join()
            assertFalse(vm.state.value.adding)
            val saved = vm.state.value.rules.single()
            assertEquals(240, saved.minGapMinutes)
            assertEquals("4h apart", saved.label)

            // Edit existing rule
            vm.startEdit(saved)
            vm.setMinGapMinutesText("180")
            vm.save().join()
            assertEquals(180, vm.state.value.rules.single().minGapMinutes)

            // Switching profile hides self's rules
            container.settings.setActiveProfileId("mom")
            vm.refresh().join()
            assertTrue(vm.state.value.rules.isEmpty())

            // Switch back and delete
            container.settings.setActiveProfileId("self")
            vm.refresh().join()
            vm.delete(saved.id).join()
            assertTrue(vm.state.value.rules.isEmpty())
        }
}
