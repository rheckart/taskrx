package com.taskrx.mobile.ui

import android.content.Intent
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasScrollAction
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollToNode
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.onceTimes
import com.taskrx.mobile.HOUR
import com.taskrx.mobile.USER
import com.taskrx.mobile.appointments.APPOINTMENT_TAG
import com.taskrx.mobile.appointments.AppointmentDetails
import com.taskrx.mobile.appointments.DoctorContact
import com.taskrx.mobile.ui.appointments.AppointmentRow
import com.taskrx.mobile.ui.appointments.AppointmentsActions
import com.taskrx.mobile.ui.appointments.AppointmentsContent
import com.taskrx.mobile.ui.appointments.AppointmentsState
import com.taskrx.mobile.ui.appointments.AppointmentsViewModel
import java.time.Instant
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue
import org.junit.Rule
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

private val NOW = Instant.parse("2026-08-06T09:00:00Z").toEpochMilli()

@RunWith(RobolectricTestRunner::class)
class AppointmentsScreenTest {
    @get:Rule val compose = createComposeRule()

    @Test
    fun `AppointmentsViewModel creates Task reminder tagged appointment and manages local doctors`() =
        withUi(NOW) {
            val vm = AppointmentsViewModel(container)
            vm.refresh().join()
            assertTrue(vm.state.value.appointments.isEmpty())
            assertTrue(vm.state.value.doctors.isEmpty())

            // Add a local doctor contact.
            vm.startAddDoctor()
            vm.setDoctorName("Dr. Patel")
            vm.setDoctorClinic("City Cardiology")
            vm.setDoctorPhone("555-0199")
            vm.setDoctorAddress("123 Main St")
            vm.saveDoctor().join()

            assertEquals(1, vm.state.value.doctors.size)
            val savedDoctor = vm.state.value.doctors.single()
            assertEquals("Dr. Patel", savedDoctor.name)

            // Also seed a non-appointment task to prove filtering ignores it.
            reminder("other", ReminderKind.Task, onceTimes(NOW + HOUR), name = "Buy groceries")

            // Add an appointment picking that doctor.
            vm.startAddAppointment()
            vm.setAppointmentTitle("Cardiology follow-up")
            vm.setAppointmentAt(NOW + 2 * HOUR)
            vm.pickDoctorForAppointment(savedDoctor)
            vm.setAppointmentNotes("Bring med list")
            vm.saveAppointment().join()

            // Verify strict ADR 0001: stored as ReminderKind.Task with "appointment" tag.
            val stored = container.reminders.list(USER).single { it.name == "Cardiology follow-up" }
            assertEquals(ReminderKind.Task, stored.kind)
            assertTrue(APPOINTMENT_TAG in stored.tags)

            // Verify only the appointment shows in the appointments list, with resolved contact details.
            val rows = vm.state.value.appointments
            assertEquals(1, rows.size)
            assertEquals("Cardiology follow-up", rows.single().reminder.name)
            assertEquals("555-0199", rows.single().details.phone)
            assertEquals("123 Main St", rows.single().details.address)
            assertEquals("Bring med list", rows.single().details.notes)

            // Delete the local doctor contact.
            vm.deleteDoctor(savedDoctor.id).join()
            assertTrue(vm.state.value.doctors.isEmpty())
        }

    @Test
    fun `AppointmentsContent fires tel and geo intents from appointment and doctor rows`() {
        val dialed = mutableListOf<Intent>()
        val mapped = mutableListOf<Intent>()
        val edited = mutableListOf<String>()

        val apptReminder =
            com.taskrx.core.domain.createReminder(
                id = "a1",
                userId = USER,
                kind = ReminderKind.Task,
                name = "Cardiology follow-up",
                schedule = onceTimes(NOW + 2 * HOUR),
                tags = listOf(APPOINTMENT_TAG),
                createdAt = NOW,
                updatedAt = NOW,
            )
        val doctor = DoctorContact("d1", "Dr. Patel", "City Cardiology", "555-0199", "123 Main St")
        val state =
            AppointmentsState(
                loading = false,
                appointments =
                    listOf(
                        AppointmentRow(
                            reminder = apptReminder,
                            details =
                                AppointmentDetails(
                                    doctorName = "Dr. Patel",
                                    clinic = "City Cardiology",
                                    phone = "555-0199",
                                    address = "123 Main St",
                                ),
                            displayAt = NOW + 2 * HOUR,
                        ),
                    ),
                doctors = listOf(doctor),
            )

        compose.setContent {
            TaskRxTheme {
                AppointmentsContent(
                    state = state,
                    actions = AppointmentsActions(onRefresh = {}, onEditReminder = { edited += it }),
                    now = { NOW },
                    onLaunchDial = { dialed += it },
                    onLaunchMap = { mapped += it },
                )
            }
        }

        compose.onNodeWithText("Cardiology follow-up").assertExists()
        compose.onNodeWithContentDescription("Call for Cardiology follow-up").performClick()
        compose.onNodeWithContentDescription("Map for Cardiology follow-up").performClick()
        compose.onNodeWithContentDescription("Edit Cardiology follow-up").performClick()
        compose.onNode(hasScrollAction()).performScrollToNode(hasContentDescription("Call Dr. Patel"))
        compose.onNodeWithContentDescription("Call Dr. Patel").performClick()
        compose.onNodeWithContentDescription("Map Dr. Patel").performClick()

        assertEquals(2, dialed.size)
        assertTrue(dialed.all { it.action == Intent.ACTION_DIAL && it.data?.scheme == "tel" })
        assertEquals(2, mapped.size)
        assertTrue(mapped.all { it.action == Intent.ACTION_VIEW && it.data?.scheme == "geo" })
        assertEquals(listOf("a1"), edited)
    }
}
