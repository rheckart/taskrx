package com.taskrx.mobile.data

import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.TimezonePolicy
import com.taskrx.core.domain.asNeededTimes
import com.taskrx.core.domain.dailyTimes
import com.taskrx.core.domain.noneTimes
import com.taskrx.core.domain.weeklyTimes
import com.taskrx.mobile.USER
import com.taskrx.mobile.withFixture
import java.time.Instant
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

private val NOW = Instant.parse("2026-08-06T09:00:00Z").toEpochMilli()

@RunWith(RobolectricTestRunner::class)
class TemplatesRepositoryTest {
    @Test
    fun `CRUD round-trip creates, lists by kind, updates, deletes, and queues E2EE events`() =
        withFixture(NOW) {
            var writes = 0
            val repo = TemplatesRepository(::eventStore, clock = { now }, newId = { "tpl-custom" }, onWrite = { writes++ })

            val med =
                repo.create(
                    userId = USER,
                    name = "Metformin",
                    kind = ReminderKind.Medication,
                    schedule = dailyTimes(listOf("08:00", "20:00")),
                    dosage = "500mg",
                    instructions = "with food",
                    timezonePolicy = TimezonePolicy.FixedZone("America/New_York"),
                    tags = listOf("morning", "diabetes"),
                    pillsPerDose = 1.5,
                    refillReminderDays = 7,
                    rxcui = "861004",
                    id = "tpl-med",
                )
            val task =
                repo.create(
                    userId = USER,
                    name = "Monthly lab check",
                    kind = ReminderKind.Task,
                    schedule = weeklyTimes(listOf(1), listOf("09:00")),
                    dosage = "ignored on task",
                    instructions = "bring requisition form",
                    tags = listOf("appointment"),
                    pillsPerDose = 2.0,
                    refillReminderDays = 5,
                    rxcui = "999",
                    id = "tpl-task",
                )

            assertEquals(2, writes)
            assertTrue(pendingEventCount() >= 2L)

            val loadedMed = assertNotNull(repo.get("tpl-med"))
            assertEquals("Metformin", loadedMed.name)
            assertEquals("500mg", loadedMed.dosage)
            assertEquals("with food", loadedMed.instructions)
            assertEquals(TimezonePolicy.FixedZone("America/New_York"), loadedMed.timezonePolicy)
            assertEquals(listOf("morning", "diabetes"), loadedMed.tags)
            assertEquals(1.5, loadedMed.pillsPerDose)
            assertEquals(7, loadedMed.refillReminderDays)
            assertEquals("861004", loadedMed.rxcui)

            val loadedTask = assertNotNull(repo.get("tpl-task"))
            assertEquals(ReminderKind.Task, loadedTask.kind)
            assertNull(loadedTask.dosage)
            assertNull(loadedTask.pillsPerDose)
            assertNull(loadedTask.refillReminderDays)
            assertNull(loadedTask.rxcui)
            assertEquals("bring requisition form", loadedTask.instructions)
            assertEquals(listOf("appointment"), loadedTask.tags)

            assertEquals(2, repo.list(USER).size)
            assertEquals(listOf(med.id), repo.list(USER, ReminderKind.Medication).map { it.id })
            assertEquals(listOf(task.id), repo.list(USER, ReminderKind.Task).map { it.id })

            now = NOW + 60_000L
            val updated = repo.upsert(loadedMed.copy(dosage = "850mg", updatedAt = now))
            assertEquals("850mg", updated.dosage)
            assertEquals(3, writes)

            repo.delete("tpl-med")
            assertNull(repo.get("tpl-med"))
            assertEquals(listOf("tpl-task"), repo.list(USER).map { it.id })
            assertEquals(4, writes)
        }

    @Test
    fun `saveFromReminder preserves medication RxCUI and strips medication-only fields on tasks`() =
        withFixture(NOW) {
            val med =
                reminder(
                    id = "r-med",
                    kind = ReminderKind.Medication,
                    schedule = dailyTimes(listOf("09:00")),
                    name = "Atorvastatin",
                ) {
                    it.copy(
                        rxcui = "617312",
                        dosage = "20mg",
                        instructions = "at bedtime",
                        timezonePolicy = TimezonePolicy.FixedZone("Europe/London"),
                        tags = listOf("evening"),
                        pillsPerDose = 1.0,
                        refillReminderDays = 10,
                    )
                }

            val savedMedTemplate = container.templates.saveFromReminder(med)
            assertEquals("Atorvastatin", savedMedTemplate.name)
            assertEquals(ReminderKind.Medication, savedMedTemplate.kind)
            assertEquals("617312", savedMedTemplate.rxcui)
            assertEquals("20mg", savedMedTemplate.dosage)
            assertEquals("at bedtime", savedMedTemplate.instructions)
            assertEquals(TimezonePolicy.FixedZone("Europe/London"), savedMedTemplate.timezonePolicy)
            assertEquals(listOf("evening"), savedMedTemplate.tags)
            assertEquals(1.0, savedMedTemplate.pillsPerDose)
            assertEquals(10, savedMedTemplate.refillReminderDays)

            val task =
                reminder(
                    id = "r-task",
                    kind = ReminderKind.Task,
                    schedule = noneTimes(),
                    name = "Call pharmacy",
                ) {
                    it.copy(
                        instructions = "refill request",
                        tags = listOf("pharmacy"),
                    )
                }
            val savedTaskTemplate = container.templates.saveFromReminder(task)
            assertEquals(ReminderKind.Task, savedTaskTemplate.kind)
            assertEquals("Call pharmacy", savedTaskTemplate.name)
            assertEquals("refill request", savedTaskTemplate.instructions)
            assertEquals(listOf("pharmacy"), savedTaskTemplate.tags)
            assertNull(savedTaskTemplate.dosage)
            assertNull(savedTaskTemplate.rxcui)
        }

    @Test
    fun `validation rejects blank names and task as-needed schedules`() =
        withFixture(NOW) {
            assertFailsWith<IllegalArgumentException> {
                container.templates.create(
                    userId = USER,
                    name = "   ",
                    kind = ReminderKind.Medication,
                    schedule = dailyTimes(listOf("08:00")),
                )
            }
            assertFailsWith<IllegalArgumentException> {
                container.templates.create(
                    userId = USER,
                    name = "Invalid task",
                    kind = ReminderKind.Task,
                    schedule = asNeededTimes(240),
                )
            }
        }
}
