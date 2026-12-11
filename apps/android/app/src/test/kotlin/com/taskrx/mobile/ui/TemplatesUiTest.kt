package com.taskrx.mobile.ui

import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.TimezonePolicy
import com.taskrx.core.domain.dailyTimes
import com.taskrx.core.domain.weeklyTimes
import com.taskrx.mobile.USER
import com.taskrx.mobile.ui.add.AddContent
import com.taskrx.mobile.ui.add.AddViewModel
import com.taskrx.mobile.ui.components.ToastKind
import com.taskrx.mobile.ui.forms.NewReminderContent
import com.taskrx.mobile.ui.forms.NewReminderViewModel
import com.taskrx.mobile.ui.reminders.EditReminderContent
import com.taskrx.mobile.ui.reminders.EditReminderViewModel
import com.taskrx.mobile.ui.reminders.RemindersViewModel
import java.time.Instant
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlinx.coroutines.runBlocking
import org.junit.Rule
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

private val TPL_NOW = Instant.parse("2026-08-06T09:00:00Z").toEpochMilli()

@RunWith(RobolectricTestRunner::class)
class TemplatesUiTest {
    @get:Rule val compose = createComposeRule()

    @Test
    fun `AddViewModel applies all template fields including timezone, tags, supply, and rxcui, and saves them`() =
        withUi(TPL_NOW) {
            val tpl =
                container.templates.create(
                    userId = USER,
                    name = "Metformin Morning",
                    kind = ReminderKind.Medication,
                    schedule = dailyTimes(listOf("08:00", "20:00")),
                    dosage = "500mg",
                    instructions = "with breakfast",
                    timezonePolicy = TimezonePolicy.FixedZone("America/New_York"),
                    tags = listOf("morning", "rx"),
                    pillsPerDose = 2.0,
                    refillReminderDays = 7,
                    rxcui = "861004",
                    id = "tpl-met",
                )

            val vm = AddViewModel(container)
            vm.refreshTemplates().join()
            assertEquals(listOf("tpl-met"), vm.state.value.templates.map { it.id })

            vm.applyTemplate(tpl)
            val state = vm.state.value
            val draft = assertNotNull(state.draft)
            assertEquals("Metformin Morning", draft.name)
            assertEquals(ReminderKind.Medication, draft.kind)
            assertEquals("500mg", draft.dosage)
            assertEquals("with breakfast", draft.instructions)
            assertEquals(dailyTimes(listOf("08:00", "20:00")), draft.schedule)
            assertEquals(TimezonePolicy.FixedZone("America/New_York"), state.timezonePolicy)
            assertEquals(listOf("morning", "rx"), state.tags)
            assertEquals(2.0, draft.pillsPerDose)
            assertEquals(7, draft.refillReminderDays)
            assertEquals("861004", draft.rxcui)
            assertTrue(state.supplyOpen)

            vm.save().join()
            val saved = container.reminders.list(USER).single()
            assertEquals("Metformin Morning", saved.name)
            assertEquals("500mg", saved.dosage)
            assertEquals("with breakfast", saved.instructions)
            assertEquals(dailyTimes(listOf("08:00", "20:00")), saved.schedule)
            assertEquals(TimezonePolicy.FixedZone("America/New_York"), saved.timezonePolicy)
            assertEquals(listOf("morning", "rx"), saved.tags)
            assertEquals(2.0, saved.pillsPerDose)
            assertEquals(7, saved.refillReminderDays)
            assertEquals("861004", container.reminders.getRxcui(saved.id))
        }

    @Test
    fun `AddViewModel deleteTemplate removes template from store and refreshes state`() =
        withUi(TPL_NOW) {
            val tpl =
                container.templates.create(
                    userId = USER,
                    name = "Weekly vitamins",
                    kind = ReminderKind.Medication,
                    schedule = weeklyTimes(listOf(0), listOf("09:00")),
                    id = "tpl-vit",
                )
            val vm = AddViewModel(container)
            vm.refreshTemplates().join()
            assertEquals(1, vm.state.value.templates.size)

            vm.deleteTemplate(tpl).join()
            assertTrue(vm.state.value.templates.isEmpty())
            assertNull(container.templates.get("tpl-vit"))
            assertEquals(ToastKind.Success, container.toaster.current.value?.kind)
        }

    @Test
    fun `NewReminderViewModel applies template and scan prefill and saves all fields`() =
        withUi(TPL_NOW) {
            val tpl =
                container.templates.create(
                    userId = USER,
                    name = "Atorvastatin",
                    kind = ReminderKind.Medication,
                    schedule = dailyTimes(listOf("21:00")),
                    dosage = "20mg",
                    instructions = "before bed",
                    timezonePolicy = TimezonePolicy.FixedZone("UTC"),
                    tags = listOf("evening"),
                    pillsPerDose = 1.0,
                    refillReminderDays = 14,
                    rxcui = "617312",
                    id = "tpl-statin",
                )
            val vm = NewReminderViewModel(container, ReminderKind.Medication)
            vm.refreshTemplates().join()
            vm.applyTemplate(tpl)

            assertEquals("Atorvastatin", vm.state.value.name)
            assertEquals("20mg", vm.state.value.dosage)
            assertEquals("before bed", vm.state.value.instructions)
            assertEquals(TimezonePolicy.FixedZone("UTC"), vm.state.value.timezonePolicy)
            assertEquals(listOf("evening"), vm.state.value.tags)
            assertEquals(1.0, vm.state.value.pillsPerDose)
            assertEquals(14, vm.state.value.refillReminderDays)
            assertEquals("617312", vm.state.value.rxcui)

            // Scan prefill updates name/dosage/rxcui without wiping schedule or timezone.
            vm.applyScanPrefill(name = "Atorvastatin Calcium", dosage = "40 MG", rxcui = "617314")
            assertEquals("Atorvastatin Calcium", vm.state.value.name)
            assertEquals("40 MG", vm.state.value.dosage)
            assertEquals("617314", vm.state.value.rxcui)
            assertEquals(dailyTimes(listOf("21:00")), vm.state.value.schedule)

            vm.save().join()
            val created = container.reminders.list(USER).single()
            assertEquals("Atorvastatin Calcium", created.name)
            assertEquals("40 MG", created.dosage)
            assertEquals("before bed", created.instructions)
            assertEquals("617314", container.reminders.getRxcui(created.id))
            assertEquals(listOf("evening"), created.tags)
            assertEquals(1.0, created.pillsPerDose)
            assertEquals(14, created.refillReminderDays)
        }

    @Test
    fun `EditReminderViewModel and RemindersViewModel save existing reminders as templates with toast`() =
        withUi(TPL_NOW) {
            val med =
                reminder(
                    id = "r-med",
                    kind = ReminderKind.Medication,
                    schedule = dailyTimes(listOf("09:00")),
                    name = "Metformin",
                ) {
                    it.copy(
                        rxcui = "861004",
                        dosage = "500mg",
                        instructions = "with meal",
                        timezonePolicy = TimezonePolicy.FixedZone("America/Chicago"),
                        tags = listOf("daily"),
                        pillsPerDose = 1.0,
                        refillReminderDays = 5,
                    )
                }

            val editVm = EditReminderViewModel(container)
            editVm.load("r-med").join()
            editVm.setName("Metformin XR")
            editVm.saveAsTemplate().join()

            val fromEdit = container.templates.list(USER).single()
            assertEquals("Metformin XR", fromEdit.name)
            assertEquals("861004", fromEdit.rxcui)
            assertEquals("500mg", fromEdit.dosage)
            assertEquals("Saved template Metformin XR", container.toaster.current.value?.message)
            assertEquals(ToastKind.Success, container.toaster.current.value?.kind)

            val listVm = RemindersViewModel(container)
            listVm.saveAsTemplate(med).join()
            assertEquals(2, container.templates.list(USER).size)
            assertEquals("Saved template Metformin", container.toaster.current.value?.message)
        }

    @Test
    fun `AddContent renders From template chips, applies on tap, and deletes on remove click`() =
        withUi(TPL_NOW) {
            container.templates.create(
                userId = USER,
                name = "Morning Statin",
                kind = ReminderKind.Medication,
                schedule = dailyTimes(listOf("08:00")),
                dosage = "20mg",
                id = "tpl-1",
            )
            container.templates.create(
                userId = USER,
                name = "Call Clinic",
                kind = ReminderKind.Task,
                schedule = weeklyTimes(listOf(1), listOf("10:00")),
                id = "tpl-2",
            )
            val vm = AddViewModel(container)
            vm.refreshTemplates().join()

            compose.setContent {
                val state by vm.state.collectAsState()
                TaskRxTheme {
                    AddContent(state, vm, now = { TPL_NOW }, voiceAvailable = false)
                }
            }

            compose.onNodeWithTag("from_template_section").assertExists()
            compose.onNodeWithText("Morning Statin · 20mg").assertExists()
            compose.onNodeWithText("Call Clinic").assertExists()

            // Delete second template
            compose.onNodeWithContentDescription("Delete template Call Clinic").performClick()
            compose.waitUntil(5_000) { vm.state.value.templates.size == 1 }
            compose.onAllNodesWithText("Call Clinic").assertCountEquals(0)

            // Apply first template
            compose.onNodeWithTag("template_chip_tpl-1").performClick()
            compose.waitUntil(5_000) { vm.state.value.draft != null }
            compose.onNodeWithText("FROM TEMPLATE").assertExists()
            compose.onNodeWithText("Save medication").performScrollTo().assertExists()
        }

    @Test
    fun `EditReminderContent Save as template button creates a template`() =
        withUi(TPL_NOW) {
            reminder("r-edit", name = "Vitamin D", schedule = dailyTimes(listOf("09:00"))) {
                it.copy(dosage = "1000 IU")
            }
            val vm = EditReminderViewModel(container)
            vm.load("r-edit").join()

            compose.setContent {
                val state by vm.state.collectAsState()
                TaskRxTheme {
                    EditReminderContent(state, vm, now = { TPL_NOW })
                }
            }

            compose.onNodeWithTag("save_as_template_button").performScrollTo().performClick()
            compose.waitUntil(5_000) { runBlocking { container.templates.list(USER).isNotEmpty() } }
            val created = container.templates.list(USER).single()
            assertEquals("Vitamin D", created.name)
            assertEquals("1000 IU", created.dosage)
        }

    @Test
    fun `NewReminderContent shows Scan barcode button for medications only`() =
        withUi(TPL_NOW) {
            var scanned = 0
            val medVm = NewReminderViewModel(container, ReminderKind.Medication)
            compose.setContent {
                val state by medVm.state.collectAsState()
                TaskRxTheme {
                    NewReminderContent(state, medVm, now = { TPL_NOW }, onScanBarcode = { scanned++ })
                }
            }
            compose.onNodeWithTag("scan_barcode_button").performClick()
            assertEquals(1, scanned)
        }
}
