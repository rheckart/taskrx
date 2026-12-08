package com.taskrx.core.events

import com.taskrx.core.domain.InstanceStatus
import com.taskrx.core.domain.Notice
import com.taskrx.core.domain.NoticeResolution
import com.taskrx.core.domain.PhaseRule
import com.taskrx.core.domain.Priority
import com.taskrx.core.domain.Profile
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.SourceKind
import com.taskrx.core.domain.WatchedSource
import com.taskrx.core.domain.createReminder
import com.taskrx.core.domain.cycleTimes
import com.taskrx.core.domain.dailyTimes
import com.taskrx.core.domain.instanceIdFor
import com.taskrx.core.domain.phasedTimes
import java.nio.file.Files
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

class EventStoreTest {
    @Test
    fun `recovery keys validate and derive mailbox pubkeys`() {
        val key = RecoveryKeys.generate()
        assertTrue(key.startsWith("TRXK-"))
        assertTrue(RecoveryKeys.isValid(key))
        assertTrue(RecoveryKeys.isValid(key.lowercase().replace('-', ' ')))
        assertFalse(RecoveryKeys.isValid("TRXK-INVALID"))

        val pub = RecoveryKeys.mailboxPubkey(key)
        assertTrue(pub.isNotEmpty())
        assertFailsWith<IllegalArgumentException> {
            RecoveryKeys.mailboxPubkey("bad-key")
        }
    }

    @Test
    fun `typed reminder, instance, notice, watch source, sync, and adoption flows`() {
        val key = RecoveryKeys.generate()
        val expectedPub = RecoveryKeys.mailboxPubkey(key)

        EventStore.openInMemory(key, "dev-kotlin-a").use { storeA ->
            EventStore.openInMemory(key, "dev-kotlin-b").use { storeB ->
                assertEquals(expectedPub, storeA.mailboxPubkeyBase64())

                val rem = createReminder(
                    id = "rem-1",
                    userId = "local",
                    kind = ReminderKind.Medication,
                    name = "Atorvastatin",
                    dosage = "20mg",
                    schedule = dailyTimes(listOf("21:00")),
                    priority = Priority.High,
                    pillsRemaining = 30.0,
                    pillsPerDose = 1.0,
                    createdAt = 1_000L,
                    updatedAt = 1_000L,
                )
                val createEvtId = storeA.createReminder(rem, "83367", 1_000L)
                assertTrue(createEvtId.isNotEmpty())
                assertEquals("83367", storeA.getReminderRxcui("rem-1"))
                assertNull(storeA.getReminderRxcui("missing"))
                assertNull(storeA.getReminder("missing"))

                storeA.updateReminderPatchJson(
                    "rem-1",
                    """{"instructions":{"op":"set","value":"with water"}}""",
                    2_000L,
                    2_000L,
                )
                assertEquals("with water", storeA.getReminder("rem-1")?.instructions)

                storeA.setSupply("rem-1", 25.0, 2_500L, 2_500L)
                assertEquals(25.0, storeA.getReminder("rem-1")?.pillsRemaining)

                val instId = instanceIdFor("rem-1", 10_000L)
                assertNull(storeA.getInstance(instId))
                assertNull(storeA.lastCompletedFor("local", "rem-1"))

                val ansId = storeA.answerOccurrence(
                    AnswerOccurrenceInput(
                        instanceId = instId,
                        reminderId = "rem-1",
                        userId = "local",
                        reminderKind = ReminderKind.Medication,
                        scheduledTime = 10_000L,
                        status = InstanceStatus.Completed,
                        completedAt = 10_200L,
                        snoozedUntil = null,
                        snoozeCountDelta = 0,
                        notes = "taken",
                        createdAt = 10_000L,
                        updatedAt = 10_200L,
                    ),
                    10_200L,
                )
                assertEquals(listOf(ansId), storeA.activeAnswerEventIds(instId))
                assertEquals(24.0, storeA.getReminder("rem-1")?.pillsRemaining)
                assertEquals(instId, storeA.lastCompletedFor("local", "rem-1")?.id)
                assertEquals(1, storeA.allInstancesForOccurrence("local", "rem-1", 10_000L).size)

                storeA.reopenOccurrence(instId, 11_000L, 11_000L)
                assertEquals(InstanceStatus.Pending, storeA.getInstance(instId)?.status)
                assertEquals(25.0, storeA.getReminder("rem-1")?.pillsRemaining)
                assertEquals(1, storeA.pendingInstancesThrough("local", 12_000L).size)
                assertEquals(1, storeA.listInstances("local", "rem-1", ReminderKind.Medication, 0L, 20_000L, InstanceStatus.Pending).size)
                assertEquals(1, storeA.listInstances("local", null, null, null, null, null).size)

                // Notices + sealed notice + watch sources
                assertNull(storeA.getNotice("n1"))
                assertNull(storeA.findNoticeByExternalId("local", "ext-1"))
                val notice = Notice(
                    id = "n1",
                    userId = "local",
                    sourceKind = SourceKind.Email,
                    sourceValue = "rx@example.com",
                    title = "Refill",
                    sentence = "Ready tomorrow",
                    receivedAt = 5_000L,
                    externalId = "ext-1",
                    resolution = NoticeResolution.None,
                    resolvedAt = null,
                    createdAt = 5_000L,
                    updatedAt = 5_000L,
                )
                storeA.recordNotice(notice, 5_000L)
                assertNotNull(storeA.getNotice("n1"))
                assertNotNull(storeA.findNoticeByExternalId("local", "ext-1"))
                storeA.resolveNotice("n1", NoticeResolution.NewTask, 5_500L, 5_500L, 5_500L)
                assertEquals(1, storeA.listNotices("local", NoticeResolution.NewTask).size)
                storeA.resolveNotice("n1", NoticeResolution.Dismissed, 5_700L, 5_700L, 5_700L)
                assertEquals(1, storeA.listNotices("local", NoticeResolution.Dismissed).size)
                storeA.resolveNotice("n1", NoticeResolution.Applied, 6_000L, 6_000L, 6_000L)
                assertEquals(1, storeA.listNotices("local", NoticeResolution.Applied).size)
                assertEquals(1, storeA.listNotices("local", null).size)

                val sealedJson = RecoveryKeys.sealNoticeEnvelopeJson(
                    recipientPubkeyBase64 = expectedPub,
                    eventId = "sealed-k1",
                    hlcWallMs = 7_000L,
                    hlcCounter = 0L,
                    deviceId = "relay",
                    domainEventJson = """{"type":"noticeRecorded","noticeId":"n2","userId":"local","sourceKind":"email","sourceValue":"lab@example.com","title":"Lab","receivedAt":7000,"createdAt":7000,"updatedAt":7000}""",
                )
                val sealedReport = storeA.ingestRemoteEventsJson("[$sealedJson]")
                assertEquals(EventIngestReport(accepted = 1, duplicates = 0, rejected = 0, highestServerSeq = null), sealedReport)
                assertNotNull(storeA.getNotice("n2"))
                storeA.deleteNotice("n2", 7_100L, 7_100L)
                assertNull(storeA.getNotice("n2"))

                assertNull(storeA.getWatchSource("ws1"))
                val ws = WatchedSource(
                    id = "ws1",
                    userId = "local",
                    kind = SourceKind.Email,
                    value = "rx@example.com",
                    label = "Pharmacy",
                    createdAt = 1_000L,
                    updatedAt = 1_000L,
                )
                storeA.upsertWatchSource(ws, 8_000L)
                assertNotNull(storeA.getWatchSource("ws1"))
                assertEquals(listOf("rx@example.com"), storeA.watchedEmails("local"))
                assertEquals(1, storeA.listWatchSources("local").size)
                storeA.deleteWatchSource("ws1", 8_500L, 8_500L)
                assertNull(storeA.getWatchSource("ws1"))

                // Raw append + adoption + relay sync A -> B
                storeA.appendEventsJson(
                    """[{"type":"watchedSourceUpserted","sourceId":"ws2","userId":"local","kind":"email","value":"clinic@example.com","label":"Clinic","createdAt":1000,"updatedAt":9000}]""",
                    9_000L,
                )
                storeA.adoptLocalUser("local", "user-signed-in", 12_000L)

                val pendingJson = storeA.pendingEventsJson()
                val pendingCount = storeA.pendingCount()
                assertTrue(pendingCount > 0L)

                val ingestReport = storeB.ingestRemoteEventsJson(pendingJson)
                assertEquals(pendingCount.toInt(), ingestReport.accepted)
                assertEquals(0, ingestReport.rejected)

                assertEquals(
                    storeA.listReminders("user-signed-in", ReminderKind.Medication, true),
                    storeB.listReminders("user-signed-in", null, false),
                )
                assertEquals(listOf("clinic@example.com"), storeB.watchedEmails("user-signed-in"))

                // Mark pushed & cursor/meta checks
                val acked = storeA.markPushedJson("""["$createEvtId"]""")
                assertEquals(1L, acked)
                assertNull(storeA.lastServerSeq())
                storeA.setLastServerSeq(42L)
                assertEquals(42L, storeA.lastServerSeq())
                assertNull(storeA.metaGet("missing-meta"))
                storeA.metaSet("sync_state", "ok")
                assertEquals("ok", storeA.metaGet("sync_state"))
            }
        }
    }

    @Test
    fun `file-backed WAL persistence, legacy snapshot import, and error mapping`() {
        val tmpDir = Files.createTempDirectory("taskrx_kt_event_store")
        val dbPath = tmpDir.resolve("events.sqlite3").toString()
        val key = RecoveryKeys.generate()

        val legacyJson = """
            {
              "reminders": [{
                "id": "r-leg",
                "userId": "u1",
                "kind": "medication",
                "name": "Lisinopril",
                "schedule": {"type": "daily", "times": ["08:00"]},
                "priority": "normal",
                "pillsRemaining": 20.0,
                "pillsPerDose": 1.0,
                "active": true,
                "createdAt": 1000,
                "updatedAt": 2000
              }],
              "instances": [{
                "id": "legacy-inst-99",
                "reminderId": "r-leg",
                "userId": "u1",
                "reminderKind": "medication",
                "scheduledTime": 1500,
                "status": "completed",
                "completedAt": 1600,
                "snoozeCount": 0,
                "createdAt": 1500,
                "updatedAt": 1600
              }],
              "notices": [],
              "watchSources": []
            }
        """.trimIndent()

        EventStore.open(dbPath, key, "android-1").use { store ->
            val rep1 = store.importLegacySnapshotJson(legacyJson, 5_000L)
            assertEquals(
                EventImportReport(
                    remindersImported = 1,
                    instancesImported = 1,
                    noticesImported = 0,
                    watchSourcesImported = 0,
                    eventsCreated = 3,
                    eventsSkipped = 0,
                ),
                rep1,
            )
            assertEquals(20.0, store.getReminder("r-leg")?.pillsRemaining)
        }

        EventStore.open(dbPath, key, "android-1").use { reopened ->
            assertEquals(20.0, reopened.getReminder("r-leg")?.pillsRemaining)
            val rep2 = reopened.importLegacySnapshotJson(legacyJson, 6_000L)
            assertEquals(0, rep2.eventsCreated)
            assertEquals(3, rep2.eventsSkipped)
            assertFailsWith<IllegalArgumentException> {
                reopened.appendEventsJson("{not-json", 7_000L)
            }
        }

        assertFailsWith<IllegalArgumentException> {
            EventStore.openInMemory("bad-recovery-key", "dev")
        }
        assertFailsWith<IllegalArgumentException> {
            EventStore.open(dbPath, RecoveryKeys.generate(), "android-1")
        }
        assertFailsWith<IllegalArgumentException> {
            RecoveryKeys.sealNoticeEnvelopeJson("bad-pk", "e1", 1L, -1L, "d", "{}")
        }

        tmpDir.toFile().deleteRecursively()
    }

    @Test
    fun `variable unitsConsumed PN-counter, timestamp edit preservation, reanchoring, and reopen`() {
        val key = RecoveryKeys.generate()
        EventStore.openInMemory(key, "dev-a").use { storeA ->
            EventStore.openInMemory(key, "dev-b").use { storeB ->
                val med =
                    createReminder(
                        id = "med-v",
                        userId = "u1",
                        kind = ReminderKind.Medication,
                        name = "Prednisone",
                        dosage = "5mg",
                        schedule = dailyTimes(listOf("09:00")),
                        pillsRemaining = 20.0,
                        pillsPerDose = 1.0,
                        refillReminderDays = 7,
                        createdAt = 1_000L,
                        updatedAt = 1_000L,
                    )
                storeA.createReminder(med, null, 1_000L)

                val legacyInstId = instanceIdFor("med-v", 10_000L)
                val varInstId = instanceIdFor("med-v", 20_000L)
                storeA.answerOccurrence(
                    AnswerOccurrenceInput(
                        instanceId = legacyInstId,
                        reminderId = "med-v",
                        userId = "u1",
                        reminderKind = ReminderKind.Medication,
                        scheduledTime = 10_000L,
                        status = InstanceStatus.Completed,
                        completedAt = 10_100L,
                        snoozedUntil = null,
                        snoozeCountDelta = 0,
                        notes = null,
                        createdAt = 10_000L,
                        updatedAt = 10_100L,
                    ),
                    10_100L,
                )
                storeA.answerOccurrence(
                    AnswerOccurrenceInput(
                        instanceId = varInstId,
                        reminderId = "med-v",
                        userId = "u1",
                        reminderKind = ReminderKind.Medication,
                        scheduledTime = 20_000L,
                        status = InstanceStatus.Completed,
                        completedAt = 20_100L,
                        snoozedUntil = null,
                        snoozeCountDelta = 0,
                        notes = null,
                        createdAt = 20_000L,
                        updatedAt = 20_100L,
                        unitsConsumed = 2.5,
                    ),
                    20_100L,
                )
                // Changing completedAt with unitsConsumed = null preserves frozen 2.5
                storeA.answerOccurrence(
                    AnswerOccurrenceInput(
                        instanceId = varInstId,
                        reminderId = "med-v",
                        userId = "u1",
                        reminderKind = ReminderKind.Medication,
                        scheduledTime = 20_000L,
                        status = InstanceStatus.Completed,
                        completedAt = 20_200L,
                        snoozedUntil = null,
                        snoozeCountDelta = 0,
                        notes = null,
                        createdAt = 20_000L,
                        updatedAt = 20_200L,
                    ),
                    20_200L,
                )
                assertNull(storeA.getInstance(legacyInstId)?.unitsConsumed)
                assertEquals(2.5, storeA.getInstance(varInstId)?.unitsConsumed)

                // Updating pillsPerDose to 2.0 affects legacy (null) dose only; frozen 2.5 stays 2.5 -> 20 - 4.5 = 15.5
                storeA.updateReminderPatchJson(
                    "med-v",
                    """{"pillsPerDose":{"op":"set","value":2.0}}""",
                    21_000L,
                    21_000L,
                )
                assertEquals(15.5, storeA.getReminder("med-v")?.pillsRemaining)

                // SupplySet re-anchoring to 0.3 + three 0.1 doses -> exact 0.0 (float dust cleaned)
                storeA.setSupply("med-v", 0.3, 30_000L, 30_000L)
                val postIds =
                    (0L until 3L).map { k ->
                        val sched = 40_000L + k * 1_000L
                        val iid = instanceIdFor("med-v", sched)
                        storeA.answerOccurrence(
                            AnswerOccurrenceInput(
                                instanceId = iid,
                                reminderId = "med-v",
                                userId = "u1",
                                reminderKind = ReminderKind.Medication,
                                scheduledTime = sched,
                                status = InstanceStatus.Completed,
                                completedAt = sched + 50L,
                                snoozedUntil = null,
                                snoozeCountDelta = 0,
                                notes = null,
                                createdAt = sched,
                                updatedAt = sched + 50L,
                                unitsConsumed = 0.1,
                            ),
                            sched + 50L,
                        )
                        iid
                    }
                assertEquals(0.0, storeA.getReminder("med-v")?.pillsRemaining)

                // Reopening pre-anchor variable dose must not change post-anchor supply
                storeA.reopenOccurrence(varInstId, 50_000L, 50_000L)
                assertNull(storeA.getInstance(varInstId)?.unitsConsumed)
                assertEquals(0.0, storeA.getReminder("med-v")?.pillsRemaining)

                // Reopening post-anchor dose refunds exact 0.1 and clears unitsConsumed
                storeA.reopenOccurrence(postIds[0], 51_000L, 51_000L)
                assertNull(storeA.getInstance(postIds[0])?.unitsConsumed)
                assertEquals(0.1, storeA.getReminder("med-v")?.pillsRemaining)

                // Sync to peer store B and confirm identical projection
                storeB.ingestRemoteEventsJson(storeA.pendingEventsJson())
                assertEquals(storeA.getReminder("med-v"), storeB.getReminder("med-v"))
                assertEquals(
                    storeA.listInstances("u1", "med-v", null, null, null, null),
                    storeB.listInstances("u1", "med-v", null, null, null, null),
                )
            }
        }
    }

    @Test
    fun `cycle and phased schedules round-trip through E2EE EventStore and sync`() {
        val key = RecoveryKeys.generate()
        EventStore.openInMemory(key, "dev-a").use { storeA ->
            EventStore.openInMemory(key, "dev-b").use { storeB ->
                val cycleMed =
                    createReminder(
                        id = "med-cycle",
                        userId = "u1",
                        kind = ReminderKind.Medication,
                        name = "Cycle Med",
                        schedule = cycleTimes("2026-08-01", 21, 7, listOf("09:00"), 1.5),
                        createdAt = 1_000L,
                        updatedAt = 1_000L,
                    )
                val phasedMed =
                    createReminder(
                        id = "med-phased",
                        userId = "u1",
                        kind = ReminderKind.Medication,
                        name = "Taper Med",
                        schedule =
                            phasedTimes(
                                "2026-08-01",
                                listOf(
                                    PhaseRule(5, listOf("09:00"), 3.0),
                                    PhaseRule(2, emptyList()),
                                    PhaseRule(5, listOf("09:00"), 1.0),
                                ),
                            ),
                        createdAt = 1_000L,
                        updatedAt = 1_000L,
                    )
                storeA.createReminder(cycleMed, null, 1_000L)
                storeA.createReminder(phasedMed, null, 1_000L)

                storeB.ingestRemoteEventsJson(storeA.pendingEventsJson())

                assertEquals(cycleMed.schedule, storeB.getReminder("med-cycle")?.schedule)
                assertEquals(phasedMed.schedule, storeB.getReminder("med-phased")?.schedule)
            }
        }
    }

    @Test
    fun `profiles upsert, list, get, archive, sync, and filter reminders`() {
        val key = RecoveryKeys.generate()
        EventStore.openInMemory(key, "dev-a").use { storeA ->
            EventStore.openInMemory(key, "dev-b").use { storeB ->
                val defaultProfiles = storeA.listProfiles("u1")
                assertEquals(listOf("self"), defaultProfiles.map { it.id })
                assertNull(storeA.getProfile("u1", "missing"))

                val mom = Profile("mom", "u1", "Mom", true, 1_000L, 1_000L)
                storeA.upsertProfile(mom, 1_000L)
                assertEquals("Mom", storeA.getProfile("u1", "mom")?.name)

                val rSelf = createReminder("r-self", "u1", ReminderKind.Medication, "A", createdAt = 1_000L, updatedAt = 1_000L)
                val rMom = createReminder("r-mom", "u1", ReminderKind.Task, "B", active = false, createdAt = 1_000L, updatedAt = 1_000L, profileId = "mom")
                storeA.createReminder(rSelf, null, 1_000L)
                storeA.createReminder(rMom, null, 1_000L)

                assertEquals(1, storeA.listRemindersForProfile("u1").size)
                assertEquals(listOf("r-mom"), storeA.listRemindersForProfile("u1", profileId = "mom", kind = ReminderKind.Task, includeInactive = true).map { it.id })
                assertEquals(emptyList<String>(), storeA.listRemindersForProfile("u1", profileId = "mom", kind = null, includeInactive = false).map { it.id })

                assertFailsWith<IllegalArgumentException> {
                    storeA.archiveProfile("self", 2_000L, 2_000L)
                }
                storeA.archiveProfile("mom", 2_000L, 2_000L)
                assertEquals(listOf("self"), storeA.listProfiles("u1").map { it.id })
                assertEquals(2, storeA.listProfiles("u1", includeArchived = true).size)

                storeB.ingestRemoteEventsJson(storeA.pendingEventsJson())
                assertEquals(2, storeB.listProfiles("u1", includeArchived = true).size)
                assertEquals("mom", storeB.getReminder("r-mom")?.profileId)
            }
        }
    }
}
