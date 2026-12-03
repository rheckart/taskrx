package com.taskrx.mobile

import androidx.test.core.app.ApplicationProvider
import com.taskrx.core.domain.InstanceStatus
import com.taskrx.core.domain.Reminder
import com.taskrx.core.domain.ReminderInstance
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.ScheduleTimes
import com.taskrx.core.domain.noneTimes
import com.taskrx.core.events.AnswerOccurrenceInput
import com.taskrx.core.events.EventStore
import com.taskrx.mobile.data.CreateReminderInput
import com.taskrx.mobile.data.MasterKeyStore
import com.taskrx.mobile.ui.search.DrugSearchService
import com.taskrx.mobile.ui.search.OfflineDrugSearch
import kotlinx.coroutines.runBlocking

const val USER = "user-1"
const val HOUR = 3_600_000L
const val DAY = 24 * HOUR

/**
 * An in-memory encrypted [EventStore] with the real [AppContainer] over it, a clock the test
 * moves by hand, and ids that count up.
 */
class Fixture(var now: Long, drugSearch: DrugSearchService = OfflineDrugSearch) {
    private var counter = 0

    val keyStore: MasterKeyStore = MasterKeyStore.inMemory { "test-device" }
    val recoveryKey: String = keyStore.getOrCreateRecoveryKey()
    val eventStore: EventStore = EventStore.openInMemory(recoveryKey, keyStore.deviceId())

    val container =
        AppContainer(
            ApplicationProvider.getApplicationContext(),
            initialEventStore = eventStore,
            keyStore = keyStore,
            clock = { now },
            newId = { "id-${++counter}" },
            drugSearch = drugSearch,
        )

    fun close() = container.eventStore.close()

    /** Destroys the underlying EventStore handle so subsequent repository calls throw cleanly. */
    fun breakStore() = container.eventStore.close()

    /** Creates a Reminder as of [createdAt] (the clock is put back afterwards). */
    suspend fun reminder(
        id: String,
        kind: ReminderKind = ReminderKind.Medication,
        schedule: ScheduleTimes = noneTimes(),
        createdAt: Long = now,
        name: String = "Reminder $id",
        configure: (CreateReminderInput) -> CreateReminderInput = { it },
    ): Reminder {
        val present = now
        now = createdAt
        try {
            return container.reminders.create(
                configure(CreateReminderInput(id = id, userId = USER, kind = kind, name = name, schedule = schedule)),
            )
        } finally {
            now = present
        }
    }

    /**
     * Appends an Instance under a legacy random id (`legacy-...`) instead of the deterministic
     * occurrence id, simulating two rows sharing one moment (issue #21).
     */
    suspend fun legacyInstance(
        reminderId: String,
        scheduledTime: Long,
        kind: ReminderKind = ReminderKind.Medication,
        status: InstanceStatus = InstanceStatus.Pending,
    ): ReminderInstance {
        val id = "legacy-${++counter}"
        container.eventStore.answerOccurrence(
            AnswerOccurrenceInput(
                instanceId = id,
                reminderId = reminderId,
                userId = USER,
                reminderKind = kind,
                scheduledTime = scheduledTime,
                status = status,
                completedAt = if (status == InstanceStatus.Completed) now else null,
                snoozedUntil = null,
                snoozeCountDelta = 0,
                notes = null,
                createdAt = now,
                updatedAt = now,
            ),
            now,
        )
        return requireNotNull(container.eventStore.getInstance(id))
    }

    fun pendingEventCount(): Long = container.eventStore.pendingCount()
}

/** Runs [block] against a fresh [Fixture] and always closes it. */
fun withFixture(now: Long, block: suspend Fixture.() -> Unit) {
    val fixture = Fixture(now)
    try {
        runBlocking { fixture.block() }
    } finally {
        fixture.close()
    }
}
