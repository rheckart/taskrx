package com.taskrx.core.template

import com.taskrx.core.domain.APPOINTMENT_TAG
import com.taskrx.core.domain.Priority
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.TimezonePolicy
import com.taskrx.core.domain.createReminder
import com.taskrx.core.domain.dailyTimes
import com.taskrx.core.domain.noneTimes
import com.taskrx.core.events.EventStore
import com.taskrx.core.events.RecoveryKeys
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertNull
import kotlin.test.assertTrue

class TemplateTest {
    @Test
    fun `builds templates from reminders and converts back to drafts`() {
        val med = createReminder(
            id = "med-1",
            userId = "u1",
            kind = ReminderKind.Medication,
            name = "Metformin",
            dosage = "500mg",
            instructions = "With dinner",
            schedule = dailyTimes(listOf("19:00")),
            tags = listOf("daily"),
            pillsPerDose = 1.0,
            refillReminderDays = 7,
            createdAt = 100,
            updatedAt = 100,
            timezonePolicy = TimezonePolicy.FixedZone("America/New_York"),
        )
        val medTpl = templateFromReminder(med, id = "tpl-1", nowMs = 500, rxcui = "860975")
        assertEquals("tpl-1", medTpl.id)
        assertEquals("u1", medTpl.userId)
        assertEquals("Metformin", medTpl.name)
        assertEquals(ReminderKind.Medication, medTpl.kind)
        assertEquals("500mg", medTpl.dosage)
        assertEquals("With dinner", medTpl.instructions)
        assertEquals(TimezonePolicy.FixedZone("America/New_York"), medTpl.timezonePolicy)
        assertEquals(listOf("daily"), medTpl.tags)
        assertEquals(1.0, medTpl.pillsPerDose)
        assertEquals(7, medTpl.refillReminderDays)
        assertEquals("860975", medTpl.rxcui)
        assertEquals(500L, medTpl.createdAt)
        assertEquals(500L, medTpl.updatedAt)
        validateTemplate(medTpl)

        val draft = templateToDraft(medTpl)
        assertEquals("Metformin", draft.name)
        assertEquals(ReminderKind.Medication, draft.kind)
        assertEquals(Priority.Normal, draft.priority)
        assertEquals("500mg", draft.dosage)
        assertEquals("With dinner", draft.instructions)
        assertEquals(med.schedule, draft.schedule)
        assertEquals(TimezonePolicy.FixedZone("America/New_York"), draft.timezonePolicy)
        assertEquals(listOf("daily"), draft.tags)
        assertEquals(1.0, draft.pillsPerDose)
        assertEquals(7, draft.refillReminderDays)
        assertEquals("860975", draft.rxcui)

        val remDraft = templateToReminderDraft(medTpl)
        assertEquals("Metformin", remDraft.name)
        assertEquals("860975", remDraft.rxcui)
        assertNull(remDraft.pillsRemaining)

        // Default rxcui=null parameter branch
        val task = createReminder(
            id = "task-1",
            userId = "u1",
            kind = ReminderKind.Task,
            name = "Dental checkup",
            schedule = noneTimes(),
            tags = listOf(APPOINTMENT_TAG),
            createdAt = 100,
            updatedAt = 100,
        )
        val taskTpl = templateFromReminder(task, id = "tpl-task", nowMs = 600)
        assertNull(taskTpl.rxcui)
        assertNull(taskTpl.dosage)
        assertEquals(listOf(APPOINTMENT_TAG), taskTpl.tags)

        assertFailsWith<IllegalArgumentException> {
            validateTemplate(medTpl.copy(name = "  "))
        }
    }

    @Test
    fun `event store supports template upsert list get delete and e2ee sync`() {
        val key = RecoveryKeys.generate()
        EventStore.openInMemory(key, "dev-a").use { storeA ->
            EventStore.openInMemory(key, "dev-b").use { storeB ->
                val medTpl = Template(
                    id = "tpl-med",
                    userId = "u1",
                    name = "Vitamin D",
                    kind = ReminderKind.Medication,
                    dosage = "2000 IU",
                    instructions = "With lunch",
                    schedule = dailyTimes(listOf("12:00")),
                    timezonePolicy = TimezonePolicy.FollowLocalClock,
                    tags = listOf("vitamin"),
                    pillsPerDose = 1.0,
                    refillReminderDays = 10,
                    rxcui = "316672",
                    createdAt = 1_000,
                    updatedAt = 1_000,
                )
                val taskTpl = Template(
                    id = "tpl-task",
                    userId = "u1",
                    name = "Cardiology visit",
                    kind = ReminderKind.Task,
                    dosage = null,
                    instructions = "Bring log",
                    schedule = noneTimes(),
                    timezonePolicy = TimezonePolicy.FollowLocalClock,
                    tags = listOf(APPOINTMENT_TAG),
                    pillsPerDose = null,
                    refillReminderDays = null,
                    rxcui = null,
                    createdAt = 2_000,
                    updatedAt = 2_000,
                )

                assertTrue(storeA.upsertTemplate(medTpl, 1_000).isNotEmpty())
                assertTrue(storeA.upsertTemplate(taskTpl, 2_000).isNotEmpty())

                // Exercise default kind=null and explicit kind filter
                assertEquals(listOf(taskTpl, medTpl), storeA.listTemplates("u1"))
                assertEquals(listOf(medTpl), storeA.listTemplates("u1", ReminderKind.Medication))
                assertEquals(listOf(taskTpl), storeA.listTemplates("u1", ReminderKind.Task))
                assertEquals(medTpl, storeA.getTemplate("tpl-med"))
                assertNull(storeA.getTemplate("missing"))

                // Update + delete
                val updated = medTpl.copy(name = "Vitamin D3", updatedAt = 3_000)
                storeA.upsertTemplate(updated, 3_000)
                storeA.deleteTemplate("tpl-task", deletedAt = 4_000, nowMs = 4_000)
                assertNull(storeA.getTemplate("tpl-task"))
                assertEquals(listOf(updated), storeA.listTemplates("u1"))

                // Sync to device B
                val report = storeB.ingestRemoteEventsJson(storeA.pendingEventsJson())
                assertEquals(4, report.accepted)
                assertEquals(listOf(updated), storeB.listTemplates("u1"))
            }
        }
    }
}
