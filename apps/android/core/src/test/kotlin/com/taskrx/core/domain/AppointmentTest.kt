package com.taskrx.core.domain

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

class AppointmentTest {
    @Test
    fun `matches only task reminders carrying the appointment tag`() {
        assertEquals("appointment", APPOINTMENT_TAG)

        val apptTask = createReminder(
            id = "t1",
            userId = "u1",
            kind = ReminderKind.Task,
            name = "Dr. Smith",
            tags = listOf("cardiology", "appointment"),
            createdAt = 0,
            updatedAt = 0,
        )
        assertTrue(isAppointment(apptTask))

        val caseTask = apptTask.copy(tags = listOf(" Appointment "))
        assertTrue(isAppointment(caseTask))

        val plainTask = apptTask.copy(tags = listOf("errand"))
        assertFalse(isAppointment(plainTask))

        val medWithTag = apptTask.copy(kind = ReminderKind.Medication)
        assertFalse(isAppointment(medWithTag))
    }
}
