package com.taskrx.mobile.data

import com.taskrx.core.domain.SourceKind
import com.taskrx.core.domain.WatchedSource
import com.taskrx.core.events.EventStore

data class CreateWatchedSourceInput(
    val userId: String,
    val kind: SourceKind,
    val value: String,
    val label: String,
)

/**
 * Local repository for Watched sources backed by the E2EE [EventStore].
 */
class WatchSourcesRepository(
    private val eventStoreProvider: () -> EventStore,
    private val clock: Clock = SystemClock,
    private val newId: IdGenerator = RandomUuid,
    private val onWrite: () -> Unit = {},
) {
    constructor(
        eventStore: EventStore,
        clock: Clock = SystemClock,
        newId: IdGenerator = RandomUuid,
        onWrite: () -> Unit = {},
    ) : this({ eventStore }, clock, newId, onWrite)

    private val store: EventStore get() = eventStoreProvider()

    suspend fun create(input: CreateWatchedSourceInput): WatchedSource {
        val now = clock()
        val id = newId()
        val source =
            WatchedSource(
                id = id,
                userId = input.userId,
                kind = input.kind,
                value = input.value,
                label = input.label,
                createdAt = now,
                updatedAt = now,
            )
        store.upsertWatchSource(source, now)
        onWrite()
        return requireNotNull(get(id)) { "Failed to read upserted watched source" }
    }

    suspend fun list(userId: String): List<WatchedSource> = store.listWatchSources(userId)

    suspend fun get(id: String): WatchedSource? = store.getWatchSource(id)

    suspend fun updateLabel(id: String, label: String): WatchedSource {
        val existing = checkNotNull(get(id)) { "Watched source $id not found" }
        val now = clock()
        store.upsertWatchSource(existing.copy(label = label, updatedAt = now), now)
        onWrite()
        return requireNotNull(get(id)) { "Watched source $id disappeared after update" }
    }

    suspend fun remove(id: String) {
        if (get(id) == null) return
        val now = clock()
        store.deleteWatchSource(id, now, now)
        onWrite()
    }

    suspend fun watchedEmails(userId: String): List<String> =
        store.watchedEmails(userId).map { it.trim().lowercase() }.distinct()
}
