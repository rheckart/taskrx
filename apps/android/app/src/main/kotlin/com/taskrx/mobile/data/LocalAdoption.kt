package com.taskrx.mobile.data

import com.taskrx.core.events.EventStore
import com.taskrx.mobile.Session

/**
 * Hands everything written while signed out (or migrated under an earlier legacy account id)
 * to the account that signs in, by appending a `LocalUserAdopted` domain event to [EventStore].
 */
class LocalAdoption(
    private val eventStoreProvider: () -> EventStore,
    private val clock: Clock = SystemClock,
    private val onWrite: () -> Unit = {},
) {
    constructor(
        eventStore: EventStore,
        clock: Clock = SystemClock,
        onWrite: () -> Unit = {},
    ) : this({ eventStore }, clock, onWrite)

    private val store: EventStore get() = eventStoreProvider()

    suspend fun adopt(from: String, to: String): Int {
        if (from == to) return 0
        val count = store.listReminders(from, kind = null, includeInactive = true).size
        store.adoptLocalUser(from, to, clock())
        onWrite()
        return count
    }

    /**
     * Adopts both [Session.LOCAL_USER_ID] and any non-local legacy Room `userId`s captured
     * during Room v4 migration into [to].
     */
    suspend fun adoptAllLegacy(to: String): Int {
        var moved = adopt(Session.LOCAL_USER_ID, to)
        for (legacyUserId in RoomToEventStoreMigrator.readLegacyUserIds(store)) {
            if (legacyUserId != to) {
                moved += adopt(legacyUserId, to)
            }
        }
        return moved
    }
}
