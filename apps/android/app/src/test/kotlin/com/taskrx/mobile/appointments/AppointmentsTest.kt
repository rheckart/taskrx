package com.taskrx.mobile.appointments

import android.app.Application
import android.content.Intent
import androidx.test.core.app.ApplicationProvider
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.createReminder
import com.taskrx.core.domain.dailyTimes
import com.taskrx.core.domain.onceTimes
import java.time.Instant
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

private val NOW = Instant.parse("2026-08-06T09:00:00Z").toEpochMilli()

@RunWith(RobolectricTestRunner::class)
class AppointmentsTest {
    private val context: Application = ApplicationProvider.getApplicationContext()

    @Test
    fun `DoctorContactsStore creates, updates, sorts, persists, and deletes local contacts`() {
        var next = 0
        val store = DoctorContactsStore(context, newId = { "doc-${++next}" })
        assertTrue(store.list().isEmpty())

        val zed = store.create("Dr. Zeller", "Neurology", "555-0200", "200 Oak Ave")
        val patel = store.create("  Dr. Patel  ", " City Cardiology ", " 555-0199 ", " 123 Main St ")

        // Re-read from a fresh instance to verify SharedPreferences persistence.
        val reloaded = DoctorContactsStore(context).list()
        assertEquals(listOf("Dr. Patel", "Dr. Zeller"), reloaded.map { it.name })
        assertEquals("City Cardiology", reloaded.first().clinic)
        assertEquals("555-0199", reloaded.first().phone)
        assertEquals("123 Main St", reloaded.first().address)

        store.upsert(patel.copy(phone = "555-9999"))
        assertEquals("555-9999", DoctorContactsStore(context).list().first { it.id == patel.id }.phone)

        store.delete(zed.id)
        assertEquals(listOf(patel.id), DoctorContactsStore(context).list().map { it.id })

        assertFailsWith<IllegalArgumentException> { store.create("   ") }
    }

    @Test
    fun `filterAppointments selects only active Task reminders tagged appointment per ADR 0001`() {
        val apptTask =
            createReminder(
                id = "t1",
                userId = "u",
                kind = ReminderKind.Task,
                name = "Cardiology visit",
                schedule = onceTimes(NOW + 3_600_000L),
                tags = listOf("appointment"),
                createdAt = NOW,
                updatedAt = NOW,
            )
        val upperTagTask =
            createReminder(
                id = "t2",
                userId = "u",
                kind = ReminderKind.Task,
                name = "Dentist",
                schedule = onceTimes(NOW + 7_200_000L),
                tags = listOf("Appointment"),
                createdAt = NOW,
                updatedAt = NOW,
            )
        val regularTask =
            createReminder(
                id = "t3",
                userId = "u",
                kind = ReminderKind.Task,
                name = "Pick up milk",
                schedule = onceTimes(NOW + 3_600_000L),
                tags = emptyList(),
                createdAt = NOW,
                updatedAt = NOW,
            )
        val stoppedAppt =
            createReminder(
                id = "t4",
                userId = "u",
                kind = ReminderKind.Task,
                name = "Old checkup",
                schedule = onceTimes(NOW + 3_600_000L),
                tags = listOf("appointment"),
                active = false,
                createdAt = NOW,
                updatedAt = NOW,
            )
        val taggedMedication =
            createReminder(
                id = "m1",
                userId = "u",
                kind = ReminderKind.Medication,
                name = "Metformin",
                schedule = dailyTimes(listOf("09:00")),
                tags = listOf("appointment"),
                createdAt = NOW,
                updatedAt = NOW,
            )

        assertTrue(apptTask.isAppointment())
        assertTrue(upperTagTask.isAppointment())
        assertFalse(regularTask.isAppointment())
        assertFalse(taggedMedication.isAppointment())

        val filtered = filterAppointments(listOf(apptTask, upperTagTask, regularTask, stoppedAppt, taggedMedication))
        assertEquals(listOf("t1", "t2"), filtered.map { it.id })
    }

    @Test
    fun `format and parse appointment instructions round-trip and preserve plain notes`() {
        val details =
            AppointmentDetails(
                doctorName = "Dr. Patel",
                clinic = "City Cardiology",
                phone = "555-0199",
                address = "123 Main St, Suite 4",
                notes = "Bring recent lab results",
            )
        val formatted = assertNotNull(formatAppointmentInstructions(details))
        assertEquals(details, parseAppointmentInstructions(formatted))

        val plain = parseAppointmentInstructions("Fast 12 hours before blood draw")
        assertNull(plain.doctorName)
        assertNull(plain.phone)
        assertEquals("Fast 12 hours before blood draw", plain.notes)

        assertNull(formatAppointmentInstructions(AppointmentDetails()))
    }

    @Test
    fun `resolveAppointmentContact fills missing fields from matching doctor without overwriting explicit values`() {
        val contacts =
            listOf(
                DoctorContact(
                    id = "d1",
                    name = "Dr. Patel",
                    clinic = "City Cardiology",
                    phone = "555-0199",
                    address = "123 Main St",
                ),
            )
        val sparse = AppointmentDetails(doctorName = "dr. patel", address = "456 Annex Blvd")
        val resolved = resolveAppointmentContact(sparse, contacts)

        assertEquals("City Cardiology", resolved.clinic)
        assertEquals("555-0199", resolved.phone)
        assertEquals("456 Annex Blvd", resolved.address)
    }

    @Test
    fun `buildDialIntent and buildMapIntent produce tel and geo intents and return null on blank`() {
        assertNull(buildDialIntent(null))
        assertNull(buildDialIntent("   "))
        val dial = assertNotNull(buildDialIntent(" +1 (555) 019-9999 "))
        assertEquals(Intent.ACTION_DIAL, dial.action)
        assertEquals("tel", dial.data?.scheme)
        assertTrue(dial.data.toString().startsWith("tel:"))

        assertNull(buildMapIntent(null))
        assertNull(buildMapIntent("   "))
        val map = assertNotNull(buildMapIntent("123 Main St, Suite 4"))
        assertEquals(Intent.ACTION_VIEW, map.action)
        assertEquals("geo", map.data?.scheme)
        assertTrue(map.data.toString().startsWith("geo:0,0?q="))
    }
}
