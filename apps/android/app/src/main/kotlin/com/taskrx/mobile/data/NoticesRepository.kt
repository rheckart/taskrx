package com.taskrx.mobile.data

import com.taskrx.core.domain.Notice
import com.taskrx.core.domain.NoticeResolution
import com.taskrx.core.domain.SourceKind
import com.taskrx.core.events.EventStore

data class CreateNoticeInput(
    val userId: String,
    val sourceKind: SourceKind,
    val sourceValue: String,
    val title: String,
    val sentence: String? = null,
    val receivedAt: Long,
    val externalId: String? = null,
    val resolution: NoticeResolution = NoticeResolution.None,
    val resolvedAt: Long? = null,
)

/**
 * Local repository for Notices backed by the E2EE [EventStore].
 */
class NoticesRepository(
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

    suspend fun create(input: CreateNoticeInput): Notice {
        val now = clock()
        val id = newId()
        val notice =
            Notice(
                id = id,
                userId = input.userId,
                sourceKind = input.sourceKind,
                sourceValue = input.sourceValue,
                title = input.title,
                sentence = input.sentence,
                receivedAt = input.receivedAt,
                externalId = input.externalId,
                resolution = input.resolution,
                resolvedAt = input.resolvedAt,
                createdAt = now,
                updatedAt = now,
            )
        store.recordNotice(notice, now)
        onWrite()
        return requireNotNull(get(id)) { "Failed to read recorded notice" }
    }

    suspend fun list(userId: String, resolution: NoticeResolution? = null): List<Notice> =
        store.listNotices(userId, resolution)

    suspend fun get(id: String): Notice? = store.getNotice(id)

    suspend fun unresolvedCount(userId: String): Int =
        store.listNotices(userId, NoticeResolution.None).size

    suspend fun findByExternalId(userId: String, externalId: String): Notice? =
        store.findNoticeByExternalId(userId, externalId)

    suspend fun resolve(id: String, resolution: NoticeResolution, resolvedAt: Long? = null): Notice {
        checkNotNull(get(id)) { "Notice $id not found" }
        val now = clock()
        store.resolveNotice(id, resolution, resolvedAt ?: now, now, now)
        onWrite()
        return requireNotNull(get(id)) { "Notice $id disappeared after resolve" }
    }

    suspend fun remove(id: String) {
        if (get(id) == null) return
        val now = clock()
        store.deleteNotice(id, now, now)
        onWrite()
    }
}
