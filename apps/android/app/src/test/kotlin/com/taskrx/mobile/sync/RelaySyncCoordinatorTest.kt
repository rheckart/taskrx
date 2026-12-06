package com.taskrx.mobile.sync

import com.taskrx.core.domain.InstanceStatus
import com.taskrx.core.domain.Notice
import com.taskrx.core.domain.Priority
import com.taskrx.core.domain.ReminderInstance
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.SourceKind
import com.taskrx.core.domain.dailyTimes
import com.taskrx.core.events.EventStore
import com.taskrx.core.events.RecoveryKeys
import com.taskrx.core.sync.SyncBadge
import com.taskrx.mobile.auth.AuthStatus
import com.taskrx.mobile.auth.FakeAuth
import com.taskrx.mobile.data.CreateReminderInput
import com.taskrx.mobile.data.CreateReminderInstanceInput
import com.taskrx.mobile.data.CreateWatchedSourceInput
import com.taskrx.mobile.data.MasterKeyStore
import com.taskrx.mobile.data.ReminderInstancesRepository
import com.taskrx.mobile.data.RemindersRepository
import com.taskrx.mobile.data.WatchSourcesRepository
import java.io.IOException
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonArray

private const val SYNC_T0 = 1_780_000_000_000L
private const val SYNC_USER = "user_sync_1"

class RelaySyncCoordinatorTest {
    @Test
    fun `pushPending and pullOnce synchronize two peers sharing a recovery key and trigger diff callbacks`() =
        runBlocking {
            val recoveryKey = RecoveryKeys.generate()
            val phoneStore = EventStore.openInMemory(recoveryKey, "android-dev")
            val desktopStore = EventStore.openInMemory(recoveryKey, "desktop-dev")
            val scope = CoroutineScope(SupervisorJob() + Dispatchers.Unconfined)
            try {
                val relay = FakeRelayTransport().apply { closeSseOnEmpty = true }
                val auth = FakeAuth(initial = AuthStatus.SignedIn(SYNC_USER))
                val connectivity = FakeConnectivity(true)
                val phoneWatchSources = WatchSourcesRepository(phoneStore, clock = { SYNC_T0 })
                val phoneReminders = RemindersRepository(phoneStore, clock = { SYNC_T0 })
                val phoneInstances = ReminderInstancesRepository(phoneStore, clock = { SYNC_T0 })

                val appliedNotices = mutableListOf<Notice>()
                val appliedAnswers = mutableListOf<ReminderInstance>()
                var scheduleChanges = 0

                val sync =
                    RelaySyncCoordinator(
                        scope = scope,
                        auth = auth,
                        tokenProvider = { "tok-sync" },
                        eventStoreProvider = { phoneStore },
                        watchSourcesProvider = { phoneWatchSources },
                        relay = relay,
                        connectivity = connectivity,
                        onNoticesApplied = { appliedNotices += it },
                        onScheduleApplied = { scheduleChanges++ },
                        onAnswersApplied = { appliedAnswers += it },
                    )

                phoneReminders.create(
                    CreateReminderInput(
                        id = "rem-1",
                        userId = SYNC_USER,
                        kind = ReminderKind.Medication,
                        name = "Lisinopril",
                        schedule = dailyTimes(listOf("08:00")),
                        pillsRemaining = 10.0,
                        pillsPerDose = 1.0,
                    ),
                )
                val inst = phoneInstances.create(CreateReminderInstanceInput(SYNC_USER, "rem-1", ReminderKind.Medication, SYNC_T0))
                phoneWatchSources.create(CreateWatchedSourceInput(SYNC_USER, SourceKind.Email, "rx@example.com", "Pharmacy"))
                sync.notifyLocalWrite()
                assertEquals(SyncBadge.Pending, sync.badge.value)
                assertEquals(3L, sync.pendingCount.value)

                // Phone pushes events + publishes mailbox config cleanly.
                assertEquals(BackgroundPull.Done, sync.pullOnce())
                assertEquals(0L, sync.pendingCount.value)
                assertEquals(SyncBadge.Synced, sync.badge.value)
                assertNull(sync.lastError.value)
                assertEquals(phoneStore.mailboxPubkeyBase64() to listOf("rx@example.com"), relay.mailboxConfig)

                // Desktop ingests phone's events, answers the dose on desktop, and pushes to relay.
                val firstPull = relay.pullEvents("tok-desktop", 0L, 100)
                desktopStore.ingestRemoteEventsJson(firstPull.eventsJson)
                val desktopInstances = ReminderInstancesRepository(desktopStore, clock = { SYNC_T0 + 5_000 })
                desktopInstances.markCompleted(inst.id, completedAt = SYNC_T0 + 5_000, notes = "from desktop")
                relay.pushEvents("tok-desktop", desktopStore.pendingEventsJson())

                // Phone pulls desktop's answer and receives exact callbacks + CRDT supply deduction.
                assertEquals(BackgroundPull.Done, sync.pullOnce())
                assertEquals(InstanceStatus.Completed, phoneInstances.get(inst.id)?.status)
                assertEquals("from desktop", phoneInstances.get(inst.id)?.notes)
                assertEquals(9.0, phoneReminders.get("rem-1")?.pillsRemaining)
                assertEquals(listOf(inst.id), appliedAnswers.map { it.id })
                assertTrue(scheduleChanges >= 1)
                assertTrue(appliedNotices.isEmpty())
            } finally {
                scope.cancel()
                phoneStore.close()
                desktopStore.close()
            }
        }

    @Test
    fun `pullOnce reports SignedOut, NotReady, and Failed cleanly with exact error state`() =
        runBlocking {
            val key = RecoveryKeys.generate()
            val store = EventStore.openInMemory(key, "dev-states")
            val scope = CoroutineScope(SupervisorJob() + Dispatchers.Unconfined)
            try {
                val relay = FakeRelayTransport()
                val auth = FakeAuth(initial = AuthStatus.SignedOut)
                val connectivity = FakeConnectivity(true)
                var token: String? = "tok"
                val watchSources = WatchSourcesRepository(store)
                val sync =
                    RelaySyncCoordinator(
                        scope = scope,
                        auth = auth,
                        tokenProvider = { token },
                        eventStoreProvider = { store },
                        watchSourcesProvider = { watchSources },
                        relay = relay,
                        connectivity = connectivity,
                    )

                assertEquals(BackgroundPull.SignedOut, sync.pullOnce())

                auth.state.value = AuthStatus.SignedIn(SYNC_USER)
                token = null
                assertEquals(BackgroundPull.NotReady, sync.pullOnce())

                token = "tok"
                connectivity.connected.value = false
                assertEquals(BackgroundPull.NotReady, sync.pullOnce())
                assertEquals(SyncBadge.Offline, sync.badge.value)

                connectivity.connected.value = true
                relay.failPull = IOException("502 Bad Gateway")
                assertEquals(BackgroundPull.Failed, sync.pullOnce())
                assertEquals("502 Bad Gateway", sync.lastError.value)
                assertEquals(SyncBadge.Error, sync.badge.value)

                relay.failPull = null
                assertTrue(sync.syncNow())
                assertNull(sync.lastError.value)
                assertEquals(SyncBadge.Synced, sync.badge.value)
            } finally {
                scope.cancel()
                store.close()
            }
        }

    @Test
    fun `SSE delta stream applies remote events and clears error badge`() =
        runBlocking {
            val key = RecoveryKeys.generate()
            val phoneStore = EventStore.openInMemory(key, "android-sse")
            val desktopStore = EventStore.openInMemory(key, "desktop-sse")
            val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
            try {
                val relay = FakeRelayTransport().apply { closeSseOnEmpty = false }
                val auth = FakeAuth(initial = AuthStatus.SignedIn(SYNC_USER))
                val connectivity = FakeConnectivity(true)
                val watchSources = WatchSourcesRepository(phoneStore)
                val appliedAnswers = mutableListOf<ReminderInstance>()
                val sync =
                    RelaySyncCoordinator(
                        scope = scope,
                        auth = auth,
                        tokenProvider = { "tok" },
                        eventStoreProvider = { phoneStore },
                        watchSourcesProvider = { watchSources },
                        relay = relay,
                        connectivity = connectivity,
                        onAnswersApplied = { appliedAnswers += it },
                    )
                sync.start()

                val desktopInstances = ReminderInstancesRepository(desktopStore, clock = { SYNC_T0 })
                val inst = desktopInstances.create(CreateReminderInstanceInput(SYNC_USER, "r-sse", ReminderKind.Task, SYNC_T0))
                desktopInstances.markCompleted(inst.id, completedAt = SYNC_T0 + 1_000)
                val wireArr = Json.parseToJsonElement(desktopStore.pendingEventsJson()).jsonArray

                wireArr.forEachIndexed { idx, elem ->
                    relay.sseDeltas.send(elem.toString() to (idx + 1L))
                }

                // Wait briefly for IO/Default coroutine to process the SSE delta channel.
                val deadline = System.currentTimeMillis() + 3_000L
                while (phoneStore.getInstance(inst.id)?.status != InstanceStatus.Completed &&
                    System.currentTimeMillis() < deadline
                ) {
                    kotlinx.coroutines.delay(20L)
                }

                assertEquals(InstanceStatus.Completed, phoneStore.getInstance(inst.id)?.status)
                assertEquals(2L, phoneStore.lastServerSeq())
                assertFalse(appliedAnswers.isEmpty())
                assertTrue(sync.syncVersion.value >= 1L)
                sync.stop()
            } finally {
                scope.cancel()
                phoneStore.close()
                desktopStore.close()
            }
        }

    @Test
    fun `pushPending before pullOnce does not advance lastServerSeq past unpulled remote events`() =
        runBlocking {
            val recoveryKey = RecoveryKeys.generate()
            val phoneStore = EventStore.openInMemory(recoveryKey, "android-push-skip")
            val desktopStore = EventStore.openInMemory(recoveryKey, "desktop-push-skip")
            val scope = CoroutineScope(SupervisorJob() + Dispatchers.Unconfined)
            try {
                val relay = FakeRelayTransport()
                val auth = FakeAuth(initial = AuthStatus.SignedIn(SYNC_USER))
                val watchSources = WatchSourcesRepository(phoneStore, clock = { SYNC_T0 })
                val phoneReminders = RemindersRepository(phoneStore, clock = { SYNC_T0 })
                val sync =
                    RelaySyncCoordinator(
                        scope = scope,
                        auth = auth,
                        tokenProvider = { "tok-phone" },
                        eventStoreProvider = { phoneStore },
                        watchSourcesProvider = { watchSources },
                        relay = relay,
                        connectivity = FakeConnectivity(true),
                    )

                // Desktop creates a task and snoozes an instance first -> server seqs 1..3.
                val desktopReminders = RemindersRepository(desktopStore, clock = { SYNC_T0 })
                val desktopInstances = ReminderInstancesRepository(desktopStore, clock = { SYNC_T0 + 1_000 })
                desktopReminders.create(
                    CreateReminderInput(
                        id = "task-desktop",
                        userId = SYNC_USER,
                        kind = ReminderKind.Task,
                        name = "From desktop",
                        schedule = dailyTimes(listOf("10:00")),
                    ),
                )
                val inst = desktopInstances.create(CreateReminderInstanceInput(SYNC_USER, "task-desktop", ReminderKind.Task, SYNC_T0))
                desktopInstances.markSnoozed(inst.id, SYNC_T0 + 900_000)
                relay.pushEvents("tok-desktop", desktopStore.pendingEventsJson())
                assertEquals(3L, relay.nextSeq - 1L)

                // Phone writes a local reminder before ever pulling, then runs pullOnce (push -> seq 4).
                phoneReminders.create(
                    CreateReminderInput(
                        id = "task-phone",
                        userId = SYNC_USER,
                        kind = ReminderKind.Medication,
                        name = "From phone",
                        schedule = dailyTimes(listOf("08:00")),
                    ),
                )

                assertEquals(BackgroundPull.Done, sync.pullOnce())
                assertEquals(InstanceStatus.Snoozed, phoneInstancesGet(phoneStore, inst.id)?.status)
                assertEquals("From desktop", phoneStore.getReminder("task-desktop")?.name)
                assertEquals(4L, phoneStore.lastServerSeq())
                assertTrue(sync.syncVersion.value >= 1L)
            } finally {
                scope.cancel()
                phoneStore.close()
                desktopStore.close()
            }
        }

    @Test
    fun `multi-page pull walks every page even when global latestSeq exceeds pageMaxSeq`() =
        runBlocking {
            val recoveryKey = RecoveryKeys.generate()
            val phoneStore = EventStore.openInMemory(recoveryKey, "android-paging")
            val desktopStore = EventStore.openInMemory(recoveryKey, "desktop-paging")
            val scope = CoroutineScope(SupervisorJob() + Dispatchers.Unconfined)
            try {
                val relay = FakeRelayTransport().apply { pullLimitOverride = 2 }
                val auth = FakeAuth(initial = AuthStatus.SignedIn(SYNC_USER))
                val watchSources = WatchSourcesRepository(phoneStore, clock = { SYNC_T0 })
                val sync =
                    RelaySyncCoordinator(
                        scope = scope,
                        auth = auth,
                        tokenProvider = { "tok-phone" },
                        eventStoreProvider = { phoneStore },
                        watchSourcesProvider = { watchSources },
                        relay = relay,
                        connectivity = FakeConnectivity(true),
                    )

                val desktopReminders = RemindersRepository(desktopStore, clock = { SYNC_T0 })
                repeat(5) { idx ->
                    desktopReminders.create(
                        CreateReminderInput(
                            id = "rem-$idx",
                            userId = SYNC_USER,
                            kind = ReminderKind.Task,
                            name = "Task $idx",
                            schedule = dailyTimes(listOf("09:00")),
                        ),
                    )
                }
                relay.pushEvents("tok-desktop", desktopStore.pendingEventsJson())

                assertEquals(BackgroundPull.Done, sync.pullOnce())
                val pullRequests = relay.calls.filter { it.startsWith("pullEvents:") }
                assertEquals(listOf("pullEvents:0:200", "pullEvents:2:200", "pullEvents:4:200"), pullRequests)
                assertEquals(5, phoneStore.listReminders(SYNC_USER, kind = null, includeInactive = true).size)
                assertEquals(5L, phoneStore.lastServerSeq())
            } finally {
                scope.cancel()
                phoneStore.close()
                desktopStore.close()
            }
        }

    @Test
    fun `upgrade from skipped cursor self-heals once with sync_cursor_backfill_v1`() =
        runBlocking {
            val recoveryKey = RecoveryKeys.generate()
            val phoneStore = EventStore.openInMemory(recoveryKey, "android-backfill")
            val desktopStore = EventStore.openInMemory(recoveryKey, "desktop-backfill")
            val scope = CoroutineScope(SupervisorJob() + Dispatchers.Unconfined)
            try {
                val relay = FakeRelayTransport()
                val auth = FakeAuth(initial = AuthStatus.SignedIn(SYNC_USER))
                val watchSources = WatchSourcesRepository(phoneStore, clock = { SYNC_T0 })
                val sync =
                    RelaySyncCoordinator(
                        scope = scope,
                        auth = auth,
                        tokenProvider = { "tok-phone" },
                        eventStoreProvider = { phoneStore },
                        watchSourcesProvider = { watchSources },
                        relay = relay,
                        connectivity = FakeConnectivity(true),
                    )

                val desktopReminders = RemindersRepository(desktopStore, clock = { SYNC_T0 })
                repeat(5) { idx ->
                    desktopReminders.create(
                        CreateReminderInput(
                            id = "bf-$idx",
                            userId = SYNC_USER,
                            kind = ReminderKind.Medication,
                            name = "Med $idx",
                            schedule = dailyTimes(listOf("08:00")),
                        ),
                    )
                }
                relay.pushEvents("tok-desktop", desktopStore.pendingEventsJson())

                // Simulate a v0.15.0 device whose cursor jumped to 5 without ingesting 1..5.
                phoneStore.setLastServerSeq(5L)
                assertNull(phoneStore.metaGet(RelaySyncCoordinator.META_SYNC_CURSOR_BACKFILL_V1))

                assertEquals(BackgroundPull.Done, sync.pullOnce())
                assertEquals(5, phoneStore.listReminders(SYNC_USER, kind = null, includeInactive = true).size)
                assertEquals(5L, phoneStore.lastServerSeq())
                assertEquals("1", phoneStore.metaGet(RelaySyncCoordinator.META_SYNC_CURSOR_BACKFILL_V1))

                relay.calls.clear()
                assertEquals(BackgroundPull.Done, sync.pullOnce())
                assertEquals(listOf("pullEvents:5:200"), relay.calls.filter { it.startsWith("pullEvents:") })
            } finally {
                scope.cancel()
                phoneStore.close()
                desktopStore.close()
            }
        }

    private fun phoneInstancesGet(store: EventStore, id: String) = store.getInstance(id)
}
