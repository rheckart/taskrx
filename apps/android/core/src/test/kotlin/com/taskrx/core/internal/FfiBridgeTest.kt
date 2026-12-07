package com.taskrx.core.internal

import com.taskrx.core.asneeded.asNeededOf
import com.taskrx.core.domain.InstanceStatus
import com.taskrx.core.domain.Notice
import com.taskrx.core.domain.NoticeResolution
import com.taskrx.core.domain.NoticeRule
import com.taskrx.core.domain.Priority
import com.taskrx.core.domain.ReminderInstance
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.SourceKind
import com.taskrx.core.domain.asNeededTimes
import com.taskrx.core.domain.createReminder
import com.taskrx.core.domain.dailyTimes
import com.taskrx.core.events.AnswerOccurrenceInput
import com.taskrx.core.notices.DEFAULT_NOTICE_TIME
import com.taskrx.core.notices.ReadDate
import com.taskrx.core.notices.occurrenceOptionsAround
import com.taskrx.core.notices.proposalFor
import com.taskrx.core.notices.proposalsFor
import com.taskrx.core.notices.readNoticeDate
import com.taskrx.core.notifications.TapOutcome
import com.taskrx.core.notifications.asNeededReadySpec
import com.taskrx.core.notifications.taskIdPrefixFor
import com.taskrx.core.parser.jsTrim
import com.taskrx.core.refill.SupplyNeed
import com.taskrx.core.schedule.ScheduledOccurrence
import com.taskrx.core.timeline.timelineRowKey
import uniffi.taskrx_core.SupplyNeed as FfiSupplyNeed
import uniffi.taskrx_core.TapOutcome as FfiTapOutcome
import uniffi.taskrx_core.TaskRxCoreException
import java.time.Instant
import java.time.LocalDate
import java.time.LocalTime
import java.time.ZoneOffset
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

class FfiBridgeTest {
    @Test
    fun `ffiMessage formats all TaskRxCoreException variants`() {
        assertEquals("Invalid timezone: Bad/Zone", ffiMessage(TaskRxCoreException.InvalidTimezone("Bad/Zone")))
        assertEquals("bad arg", ffiMessage(TaskRxCoreException.InvalidArgument("bad arg")))
        assertEquals("bad json", ffiMessage(TaskRxCoreException.InvalidJson("bad json")))
        assertEquals("rejected", ffiMessage(TaskRxCoreException.Rejected("rejected")))
    }

    @Test
    fun `covers Priority High mapping and FfiTapOutcome Open mapping`() {
        assertEquals(Priority.High, Priority.High.toFfi().toDomain())
        assertEquals(TapOutcome.Open("notices"), FfiTapOutcome.Open("notices").toDomain())
    }

    @Test
    fun `covers default-argument and single-line facade helpers`() {
        assertEquals("task-r1-", taskIdPrefixFor("r1"))
        assertEquals("hello", jsTrim("\u00A0hello\u2003"))
        assertEquals("r1@1000", timelineRowKey("r1", 1000L))

        val asNeeded =
            createReminder(
                id = "r_prn",
                userId = "u1",
                kind = ReminderKind.Medication,
                name = "Ibuprofen",
                dosage = "200mg",
                schedule = asNeededTimes(240, 3),
                priority = Priority.High,
                createdAt = 0L,
                updatedAt = 0L,
            )
        val regular =
            createReminder(
                id = "r_task",
                userId = "u1",
                kind = ReminderKind.Task,
                name = "Trash",
                schedule = dailyTimes(listOf("08:00")),
                noticeRules = listOf(NoticeRule(SourceKind.Email, "city@example.com", listOf("pickup"))),
                createdAt = 0L,
                updatedAt = 0L,
            )
        assertEquals(asNeededTimes(240, 3), asNeededOf(asNeeded))
        assertNull(asNeededOf(regular))

        val readySpec = asNeededReadySpec(asNeeded, 5000L)
        assertEquals("ready-r_prn-5000", readySpec.id)
        assertTrue(readySpec.asNeeded)

        val now = Instant.parse("2026-05-01T12:00:00Z").toEpochMilli()
        assertNotNull(readNoticeDate("Pickup on May 5", now) as? ReadDate.Found)

        val readingWithTime = ReadDate.Found(LocalDate.of(2026, 5, 5), LocalTime.of(14, 30), "May 5 at 2:30pm")
        val readingDateOnly = ReadDate.Found(LocalDate.of(2026, 5, 5), null, "May 5")
        assertEquals(
            Instant.parse("2026-05-05T14:30:00Z").toEpochMilli(),
            readingWithTime.moment(ZoneOffset.UTC),
        )
        assertEquals(
            Instant.parse("2026-05-05T09:00:00Z").toEpochMilli(),
            readingDateOnly.moment(ZoneOffset.UTC, DEFAULT_NOTICE_TIME),
        )

        val notice =
            Notice(
                id = "n1",
                userId = "u1",
                sourceKind = SourceKind.Email,
                sourceValue = "city@example.com",
                title = "Holiday pickup",
                sentence = "Pickup moved to May 5",
                receivedAt = now,
                externalId = "ext1",
                resolution = NoticeResolution.None,
                resolvedAt = null,
                createdAt = now,
                updatedAt = now,
            )
        val proposals = proposalsFor(notice, listOf(regular), emptyList(), now)
        assertEquals(1, proposals.size)

        val fromReading = proposalFor(notice, regular, emptyList(), now, ZoneOffset.UTC, readingWithTime)
        assertEquals("r_task", fromReading.reminder.id)

        val options = occurrenceOptionsAround(regular, now)
        assertTrue(options.isNotEmpty())
    }

    @Test
    fun `maps doseUnits, unitsConsumed, FfiAnswerOccurrenceInput, and SupplyNeed`() {
        val occ = ScheduledOccurrence("occ-1", "r1", "Prednisone", "5mg", 1_000L, doseUnits = 2.5)
        assertEquals(occ, occ.toFfi().toDomain())

        val inst =
            ReminderInstance(
                id = "i1",
                reminderId = "r1",
                userId = "u1",
                reminderKind = ReminderKind.Medication,
                scheduledTime = 1_000L,
                status = InstanceStatus.Completed,
                completedAt = 1_100L,
                snoozedUntil = null,
                snoozeCount = 0,
                notes = null,
                createdAt = 1_000L,
                updatedAt = 1_100L,
                unitsConsumed = 2.5,
            )
        assertEquals(inst, inst.toFfi().toDomain())

        val answer =
            AnswerOccurrenceInput(
                instanceId = "i1",
                reminderId = "r1",
                userId = "u1",
                reminderKind = ReminderKind.Medication,
                scheduledTime = 1_000L,
                status = InstanceStatus.Completed,
                completedAt = 1_100L,
                snoozedUntil = null,
                snoozeCountDelta = 0,
                notes = null,
                createdAt = 1_000L,
                updatedAt = 1_100L,
                unitsConsumed = 2.5,
            )
        assertEquals(2.5, answer.toFfi().unitsConsumed)

        val need = FfiSupplyNeed("r1", "Prednisone", "5mg", 4L, 10.0, 6.0, 4.0).toDomain()
        assertEquals(
            SupplyNeed("r1", "Prednisone", "5mg", 4L, 10.0, 6.0, 4.0),
            need,
        )
    }
}
