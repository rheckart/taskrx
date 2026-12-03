package com.taskrx.core.sync

import com.taskrx.core.domain.InstanceStatus
import com.taskrx.core.domain.NoticeResolution
import com.taskrx.core.domain.NoticeRule
import com.taskrx.core.domain.OccurrenceOverride
import com.taskrx.core.domain.PauseWindow
import com.taskrx.core.domain.Priority
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.SourceKind
import com.taskrx.core.domain.WatchedSource
import com.taskrx.core.domain.dailyTimes
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull

class ServerDocsAndPayloadsTest {
    private val json = Json { ignoreUnknownKeys = true }

    @Test
    fun `ServerDocs decodes lists, maps parentLocalIds, and converts valid or invalid docs`() {
        val reminderJson =
            json.parseToJsonElement(
                """
                [
                  {
                    "_id": "cx_rem_1",
                    "_creationTime": 100.0,
                    "localId": "rem_1",
                    "userId": "u1",
                    "kind": "medication",
                    "name": "Metformin",
                    "rxcui": "6809",
                    "dosage": "500mg",
                    "instructions": "With food",
                    "schedule": {"type": "daily", "times": ["08:00"]},
                    "priority": "high",
                    "tags": ["morning"],
                    "pillsRemaining": 30.0,
                    "pillsPerDose": 1.0,
                    "refillReminderDays": 7.0,
                    "caregiverIds": [],
                    "active": true,
                    "createdAt": 1000.0,
                    "updatedAt": 2000.0,
                    "pauses": [{"from": 3000.0}],
                    "overrides": [{"from": 4000.0, "to": 5000.0}],
                    "noticeRules": [{"sourceKind": "email", "sourceValue": "rx@example.com", "terms": ["refill"]}]
                  },
                  {
                    "_id": "cx_rem_deleted",
                    "localId": "rem_deleted",
                    "userId": "u1",
                    "kind": "appointment",
                    "name": "UnknownKind",
                    "schedule": {"type": "none"},
                    "priority": "normal",
                    "active": false,
                    "createdAt": 1000.0,
                    "updatedAt": 2000.0,
                    "deletedAt": 2500.0
                  }
                ]
                """.trimIndent(),
            )
        val reminders = ServerDocs.reminders(reminderJson)
        assertEquals(2, reminders.size)
        val parents = ServerDocs.parentLocalIds(reminders)
        assertEquals("rem_1", parents["cx_rem_1"])

        val pulled = ServerDocs.toPulled(reminders[0])
        assertNotNull(pulled)
        assertEquals("rem_1", pulled.reminder.id)
        assertEquals("cx_rem_1", pulled.convexId)
        assertEquals("6809", pulled.rxcui)
        assertNull(ServerDocs.toPulled(reminders[1]))

        val instanceJson =
            json.parseToJsonElement(
                """
                [
                  {
                    "_id": "cx_inst_1",
                    "localId": "inst_1",
                    "userId": "u1",
                    "reminderId": "cx_rem_1",
                    "reminderKind": "medication",
                    "scheduledTime": 4000.0,
                    "status": "completed",
                    "completedAt": 4100.0,
                    "createdAt": 4100.0,
                    "updatedAt": 4100.0
                  },
                  {
                    "_id": "cx_inst_2",
                    "localId": "inst_2",
                    "userId": "u1",
                    "reminderId": "cx_unknown",
                    "reminderKind": "medication",
                    "scheduledTime": 4000.0,
                    "status": "pending",
                    "createdAt": 4100.0,
                    "updatedAt": 4100.0
                  }
                ]
                """.trimIndent(),
            )
        val instances = ServerDocs.instances(instanceJson)
        val pulledInst = ServerDocs.toPulled(instances[0], parents)
        assertNotNull(pulledInst)
        assertEquals("rem_1", pulledInst.instance.reminderId)
        assertEquals("cx_inst_1", pulledInst.convexId)
        assertNull(ServerDocs.toPulled(instances[1], parents))

        val pulledDirect = ServerDocs.toPulled(instances[0], "rem_1")
        assertNotNull(pulledDirect)
        assertEquals("inst_1", pulledDirect.instance.id)
        assertNull(ServerDocs.toPulled(instances[0].copy(status = "invalid"), "rem_1"))

        val noticeJson =
            json.parseToJsonElement(
                """
                [
                  {
                    "_id": "cx_notice_1",
                    "localId": "n_1",
                    "userId": "u1",
                    "sourceKind": "email",
                    "sourceValue": "rx@example.com",
                    "title": "Prescription ready",
                    "sentence": "Pick up Friday",
                    "receivedAt": 1000.0,
                    "externalId": "ext_1",
                    "resolution": "applied",
                    "resolvedAt": 1500.0,
                    "createdAt": 1000.0,
                    "updatedAt": 1500.0
                  },
                  {
                    "_id": "cx_notice_bad",
                    "localId": "n_bad",
                    "userId": "u1",
                    "sourceKind": "unknown",
                    "sourceValue": "x",
                    "title": "Bad",
                    "receivedAt": 1000.0,
                    "resolution": "none",
                    "createdAt": 1000.0,
                    "updatedAt": 1000.0
                  }
                ]
                """.trimIndent(),
            )
        val notices = ServerDocs.notices(noticeJson)
        val pulledNotice = ServerDocs.toPulled(notices[0])
        assertNotNull(pulledNotice)
        assertEquals("cx_notice_1", pulledNotice.convexId)
        assertEquals(NoticeResolution.Applied, pulledNotice.notice.resolution)
        assertNull(ServerDocs.toPulled(notices[1]))

        val sourceJson =
            json.parseToJsonElement(
                """
                [
                  {
                    "_id": "cx_src_1",
                    "localId": "src_1",
                    "userId": "u1",
                    "kind": "app",
                    "value": "com.example.pharmacy",
                    "label": "Pharmacy",
                    "createdAt": 1000.0,
                    "updatedAt": 1000.0
                  },
                  {
                    "_id": "cx_src_bad",
                    "localId": "src_bad",
                    "userId": "u1",
                    "kind": "sms",
                    "value": "bad",
                    "label": "Bad",
                    "createdAt": 1000.0,
                    "updatedAt": 1000.0
                  }
                ]
                """.trimIndent(),
            )
        val sources = ServerDocs.watchSources(sourceJson)
        val pulledSource = ServerDocs.toPulled(sources[0])
        assertNotNull(pulledSource)
        assertEquals("cx_src_1", pulledSource.convexId)
        assertEquals(
            WatchedSource("src_1", "u1", SourceKind.App, "com.example.pharmacy", "Pharmacy", 1000L, 1000L),
            pulledSource.source,
        )
        assertNull(ServerDocs.toPulled(sources[1]))
    }

    @Test
    fun `SyncPayloads encodes reminders, instances, notices, watchSources, and deletes`() {
        val schedule = dailyTimes(listOf("08:00"))
        assertEquals("daily", SyncPayloads.scheduleForServer(schedule)["type"]?.jsonPrimitive?.content)

        val fullReminder =
            SyncPayloads.reminder(
                localId = "r1",
                userId = "u1",
                kind = ReminderKind.Medication,
                name = "Aspirin",
                rxcui = "1191",
                dosage = "81mg",
                instructions = null,
                schedule = schedule,
                priority = Priority.High,
                tags = listOf("daily"),
                pillsRemaining = 10.0,
                pillsPerDose = 1.0,
                refillReminderDays = 3,
                caregiverIds = emptyList(),
                active = true,
                createdAt = 100L,
                updatedAt = 200L,
                pauses = listOf(PauseWindow(300L, null)),
                overrides = listOf(OccurrenceOverride(400L, 500L, "n1")),
                noticeRules = listOf(NoticeRule(SourceKind.Email, "a@b.com", listOf("refill"))),
            )
        assertEquals("r1", fullReminder["localId"]?.jsonPrimitive?.content)
        assertEquals("high", fullReminder["priority"]?.jsonPrimitive?.content)

        val minimalReminder =
            SyncPayloads.reminder(
                localId = "r2",
                userId = "u1",
                kind = ReminderKind.Task,
                name = "Stretch",
                rxcui = null,
                dosage = null,
                instructions = null,
                schedule = schedule,
                priority = null,
                tags = null,
                pillsRemaining = null,
                pillsPerDose = null,
                refillReminderDays = null,
                caregiverIds = null,
                active = false,
                createdAt = 100L,
                updatedAt = 200L,
            )
        assertEquals("r2", minimalReminder["localId"]?.jsonPrimitive?.content)

        val del = SyncPayloads.reminderDelete("r1", "u1", 900L)
        assertEquals("r1", del["localId"]?.jsonPrimitive?.content)

        for (res in NoticeResolution.entries) {
            val n =
                SyncPayloads.notice(
                    localId = "n_${res.wire}",
                    userId = "u1",
                    sourceKind = SourceKind.Share,
                    sourceValue = "share-1",
                    title = "Update",
                    sentence = null,
                    receivedAt = 100L,
                    externalId = null,
                    resolution = res,
                    resolvedAt = if (res == NoticeResolution.None) null else 150L,
                    createdAt = 100L,
                    updatedAt = 150L,
                )
            assertEquals(res.wire, n["resolution"]?.jsonPrimitive?.content)
        }

        val nd1 = SyncPayloads.noticeDelete("u1", 900L)
        val nd2 = SyncPayloads.noticeDelete("u1", 900L, "cx_n1")
        assertEquals(900.0, nd1["deletedAt"]?.jsonPrimitive?.content?.toDouble())
        assertEquals("cx_n1", nd2["convexId"]?.jsonPrimitive?.content)

        val ws = SyncPayloads.watchSource("ws1", "u1", SourceKind.App, "com.app", "App", 100L, 100L)
        assertEquals("ws1", ws["localId"]?.jsonPrimitive?.content)
        val wd1 = SyncPayloads.watchSourceDelete("u1", 900L)
        val wd2 = SyncPayloads.watchSourceDelete("u1", 900L, "cx_w1")
        assertEquals(900.0, wd1["deletedAt"]?.jsonPrimitive?.content?.toDouble())
        assertEquals("cx_w1", wd2["convexId"]?.jsonPrimitive?.content)

        val inst =
            SyncPayloads.instance(
                localId = "i1",
                userId = "u1",
                reminderId = "r1",
                reminderKind = ReminderKind.Medication,
                scheduledTime = 1000L,
                status = InstanceStatus.Completed,
                completedAt = 1050L,
                snoozedUntil = null,
                snoozeCount = 0,
                notes = "with water",
                createdAt = 1050L,
                updatedAt = 1050L,
            )
        assertEquals("i1", inst["localId"]?.jsonPrimitive?.content)
    }
}
