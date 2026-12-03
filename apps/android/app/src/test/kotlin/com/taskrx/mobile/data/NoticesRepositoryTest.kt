package com.taskrx.mobile.data

import com.taskrx.core.domain.NoticeResolution
import com.taskrx.core.domain.SourceKind
import com.taskrx.core.events.EventStore
import com.taskrx.mobile.USER
import com.taskrx.mobile.withFixture
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertNull
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

private const val T0 = 1_780_000_000_000L

private fun notice(
    sourceKind: SourceKind = SourceKind.Email,
    sourceValue: String = "waste@city.example",
    title: String = "Bins moved",
    sentence: String? = "Collection moves to Thursday.",
    receivedAt: Long = T0,
    externalId: String? = null,
    resolution: NoticeResolution = NoticeResolution.None,
    resolvedAt: Long? = null,
) = CreateNoticeInput(
    userId = USER,
    sourceKind = sourceKind,
    sourceValue = sourceValue,
    title = title,
    sentence = sentence,
    receivedAt = receivedAt,
    externalId = externalId,
    resolution = resolution,
    resolvedAt = resolvedAt,
)

@RunWith(RobolectricTestRunner::class)
class NoticesRepositoryTest {
    @Test
    fun `a new notice is stored and produces a pending encrypted event`() =
        withFixture(T0) {
            val created = container.notices.create(notice(externalId = "email-1"))

            assertEquals(SourceKind.Email, created.sourceKind)
            assertEquals(NoticeResolution.None, created.resolution)
            assertEquals(created, container.notices.get(created.id))
            assertEquals(1L, pendingEventCount())
        }

    @Test
    fun `a notice with no sentence or external id round-trips nulls`() =
        withFixture(T0) {
            val created = container.notices.create(notice(sentence = null, externalId = null))

            assertNull(created.sentence)
            assertNull(created.externalId)
        }

    @Test
    fun `listing is newest received first and can be narrowed to one resolution`() =
        withFixture(T0) {
            container.notices.create(notice(title = "old", receivedAt = T0))
            container.notices.create(notice(title = "new", receivedAt = T0 + 10))
            container.notices.create(notice(title = "done", receivedAt = T0 + 5, resolution = NoticeResolution.Dismissed))

            assertEquals(listOf("new", "done", "old"), container.notices.list(USER).map { it.title })
            assertEquals(listOf("done"), container.notices.list(USER, NoticeResolution.Dismissed).map { it.title })
            assertEquals(2, container.notices.list(USER, NoticeResolution.None).size)
        }

    @Test
    fun `the unresolved count is what the More menu shows`() =
        withFixture(T0) {
            container.notices.create(notice(title = "a"))
            container.notices.create(notice(title = "b"))
            container.notices.create(notice(title = "c", resolution = NoticeResolution.Applied))

            assertEquals(2, container.notices.unresolvedCount(USER))
        }

    @Test
    fun `resolving keeps the source and sentence and replicates resolution`() =
        withFixture(T0) {
            val created = container.notices.create(notice())
            now = T0 + 100

            val resolved = container.notices.resolve(created.id, NoticeResolution.Applied)

            assertEquals(NoticeResolution.Applied, resolved.resolution)
            assertEquals(T0 + 100, resolved.resolvedAt)
            assertEquals(created.title, resolved.title)
            assertEquals(created.sentence, resolved.sentence)

            EventStore.openInMemory(recoveryKey, "peer").use { peer ->
                peer.ingestRemoteEventsJson(container.eventStore.pendingEventsJson())
                val remote = peer.getNotice(created.id)!!
                assertEquals(NoticeResolution.Applied, remote.resolution)
                assertEquals(T0 + 100, remote.resolvedAt)
            }
        }

    @Test
    fun `resolving an unknown notice fails`() =
        withFixture(T0) {
            assertFailsWith<IllegalStateException> {
                container.notices.resolve("nope", NoticeResolution.Dismissed)
            }
        }

    @Test
    fun `removing a notice tombstones it locally and on peer devices`() =
        withFixture(T0) {
            val created = container.notices.create(notice())
            now = T0 + 50
            container.notices.remove(created.id)

            assertNull(container.notices.get(created.id))
            assertEquals(2L, pendingEventCount())

            EventStore.openInMemory(recoveryKey, "peer").use { peer ->
                peer.ingestRemoteEventsJson(container.eventStore.pendingEventsJson())
                assertNull(peer.getNotice(created.id))
            }
        }

    @Test
    fun `removing a notice that is already gone writes nothing`() =
        withFixture(T0) {
            val queued = pendingEventCount()

            container.notices.remove("nope")

            assertEquals(queued, pendingEventCount())
        }

    @Test
    fun `an external id finds the notice already stored for it`() =
        withFixture(T0) {
            val created = container.notices.create(notice(externalId = "email-1"))

            assertEquals(created, container.notices.findByExternalId(USER, "email-1"))
            assertNull(container.notices.findByExternalId(USER, "email-2"))
        }
}
