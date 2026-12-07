package com.taskrx.mobile.data

import com.taskrx.core.domain.InstanceStatus
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.SourceKind
import com.taskrx.core.domain.dailyTimes
import com.taskrx.core.events.EventStore
import com.taskrx.core.events.RecoveryKeys
import com.taskrx.mobile.Session
import com.taskrx.mobile.USER
import com.taskrx.mobile.auth.AuthStatus
import com.taskrx.mobile.auth.FakeAuth
import com.taskrx.mobile.sync.FakeConnectivity
import com.taskrx.mobile.sync.FakeRelayTransport
import com.taskrx.mobile.sync.RelaySyncCoordinator
import com.taskrx.mobile.withFixture
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

private const val T0 = 1_780_000_000_000L
private const val LOCAL = Session.LOCAL_USER_ID

@RunWith(RobolectricTestRunner::class)
class LocalAdoptionTest {
    @Test
    fun `what was written signed out reaches Relay once adopted by the signed-in account`() =
        withFixture(T0) {
            val reminder =
                container.reminders.create(
                    CreateReminderInput(
                        id = "m1",
                        userId = LOCAL,
                        kind = ReminderKind.Medication,
                        name = "Metformin",
                        pillsRemaining = 30.0,
                        pillsPerDose = 1.0,
                        schedule = dailyTimes(listOf("09:00")),
                    ),
                )
            container.instances.create(
                CreateReminderInstanceInput(
                    userId = LOCAL,
                    reminderId = reminder.id,
                    reminderKind = ReminderKind.Medication,
                    scheduledTime = T0,
                    status = InstanceStatus.Completed,
                    completedAt = T0,
                ),
            )

            assertEquals(1, LocalAdoption(eventStore) { now }.adopt(LOCAL, USER))

            val auth = FakeAuth(initial = AuthStatus.SignedIn(USER))
            val relay = FakeRelayTransport()
            val scope = CoroutineScope(SupervisorJob() + Dispatchers.Unconfined)
            try {
                val coordinator =
                    RelaySyncCoordinator(
                        scope = scope,
                        auth = auth,
                        tokenProvider = { "tok" },
                        eventStoreProvider = { container.eventStore },
                        watchSourcesProvider = { container.watchSources },
                        relay = relay,
                        connectivity = FakeConnectivity(),
                    )
                coordinator.syncNow()

                assertEquals(0L, container.eventStore.pendingCount())
                assertEquals(listOf("Metformin"), container.reminders.list(USER).map { it.name })
                assertEquals(29.0, container.reminders.get("m1")?.pillsRemaining)
                assertEquals(listOf(InstanceStatus.Completed), container.instances.list(InstanceFilter(userId = USER)).map { it.status })
                assertTrue(container.reminders.list(LOCAL).isEmpty())

                EventStore.openInMemory(recoveryKey, "peer-device").use { peer ->
                    peer.ingestRemoteEventsJson(kotlinx.serialization.json.JsonArray(relay.serverEvents).toString())
                    assertEquals(listOf("Metformin"), peer.listReminders(USER, null, false).map { it.name })
                    assertEquals(29.0, peer.getReminder("m1")?.pillsRemaining)
                }
            } finally {
                scope.cancel()
            }
        }

    @Test
    fun `notices and watched sources written signed out move with the account`() =
        withFixture(T0) {
            container.watchSources.create(
                CreateWatchedSourceInput(userId = LOCAL, kind = SourceKind.Email, value = "waste@city.example", label = "Waste"),
            )
            container.notices.create(
                CreateNoticeInput(
                    userId = LOCAL,
                    sourceKind = SourceKind.Share,
                    sourceValue = "share",
                    title = "Bins moved",
                    receivedAt = T0,
                ),
            )

            LocalAdoption(eventStore) { now }.adopt(LOCAL, USER)

            assertEquals(listOf("Waste"), container.watchSources.list(USER).map { it.label })
            assertEquals(listOf("Bins moved"), container.notices.list(USER).map { it.title })
            assertTrue(container.watchSources.list(LOCAL).isEmpty())
            assertTrue(container.notices.list(LOCAL).isEmpty())
        }

    @Test
    fun `adoptAllLegacy adopts both local-user and any migrated legacy Room userIds`() =
        withFixture(T0) {
            container.reminders.create(CreateReminderInput(id = "r-local", userId = LOCAL, kind = ReminderKind.Task, name = "Local task", schedule = dailyTimes(listOf("08:00"))))
            container.reminders.create(CreateReminderInput(id = "r-old-clerk", userId = "user_old_clerk", kind = ReminderKind.Medication, name = "Migrated med", schedule = dailyTimes(listOf("09:00"))))
            container.eventStore.metaSet(RoomToEventStoreMigrator.META_LEGACY_ROOM_USER_IDS, """["user_old_clerk"]""")

            val moved = LocalAdoption(eventStore) { now }.adoptAllLegacy("user-new-relay")

            assertEquals(2, moved)
            assertEquals(setOf("Local task", "Migrated med"), container.reminders.list("user-new-relay").map { it.name }.toSet())
            assertTrue(container.reminders.list(LOCAL).isEmpty())
            assertTrue(container.reminders.list("user_old_clerk").isEmpty())
        }

    @Test
    fun `another account's rows are left where they are`() =
        withFixture(T0) {
            reminder("theirs")

            assertEquals(0, LocalAdoption(eventStore) { now }.adopt(LOCAL, "user-2"))

            assertEquals(listOf("theirs"), container.reminders.list(USER).map { it.id })
        }

    @Test
    fun `reopenEventStore preserves unitsConsumed on local completed instances`() =
        withFixture(T0) {
            val med =
                container.reminders.create(
                    CreateReminderInput(
                        id = "m-reopen",
                        userId = LOCAL,
                        kind = ReminderKind.Medication,
                        name = "Prednisone",
                        pillsRemaining = 10.0,
                        pillsPerDose = 2.0,
                        schedule = dailyTimes(listOf("09:00")),
                    ),
                )
            val inst =
                container.instances.create(
                    CreateReminderInstanceInput(
                        userId = LOCAL,
                        reminderId = med.id,
                        reminderKind = ReminderKind.Medication,
                        scheduledTime = T0,
                    ),
                )
            container.instances.markCompleted(inst.id, T0 + 1_000L, unitsConsumed = 2.5)
            assertEquals(7.5, container.reminders.get(med.id)?.pillsRemaining)

            container.reopenEventStore(RecoveryKeys.generate())

            val migrated = container.instances.get(inst.id)!!
            assertEquals(2.5, migrated.unitsConsumed)
            assertEquals(7.5, container.reminders.get(med.id)?.pillsRemaining)
        }
}
