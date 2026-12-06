package com.taskrx.mobile.data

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

private fun source(
    kind: SourceKind = SourceKind.Email,
    value: String = "waste@city.example",
    label: String = "Waste",
) = CreateWatchedSourceInput(userId = USER, kind = kind, value = value, label = label)

@RunWith(RobolectricTestRunner::class)
class WatchSourcesRepositoryTest {
    @Test
    fun `a new source is stored and produces a pending encrypted event`() =
        withFixture(T0) {
            val created = container.watchSources.create(source())

            assertEquals(SourceKind.Email, created.kind)
            assertEquals("waste@city.example", created.value)
            assertEquals(created, container.watchSources.get(created.id))
            assertEquals(1L, pendingEventCount())
        }

    @Test
    fun `listing is oldest first and watchedEmails exposes normalized email addresses`() =
        withFixture(T0) {
            container.watchSources.create(source(value = "B@Example.COM", label = "B"))
            now = T0 + 10
            container.watchSources.create(source(kind = SourceKind.App, value = "com.example.app", label = "App"))
            now = T0 + 20
            container.watchSources.create(source(value = "a@example.com", label = "A"))

            assertEquals(listOf("B", "App", "A"), container.watchSources.list(USER).map { it.label })
            assertEquals(listOf("a@example.com", "b@example.com"), container.watchSources.watchedEmails(USER).sorted())
        }

    @Test
    fun `renaming keeps the address and updates projection`() =
        withFixture(T0) {
            val created = container.watchSources.create(source())
            now = T0 + 100

            val renamed = container.watchSources.updateLabel(created.id, "City waste")

            assertEquals("City waste", renamed.label)
            assertEquals(created.value, renamed.value)
            assertEquals(T0 + 100, renamed.updatedAt)
        }

    @Test
    fun `renaming an unknown source fails`() =
        withFixture(T0) {
            assertFailsWith<IllegalStateException> {
                container.watchSources.updateLabel("nope", "x")
            }
        }

    @Test
    fun `removing a source tombstones it locally and across peer devices`() =
        withFixture(T0) {
            val created = container.watchSources.create(source())
            now = T0 + 50
            container.watchSources.remove(created.id)

            assertNull(container.watchSources.get(created.id))

            EventStore.openInMemory(recoveryKey, "peer").use { peer ->
                peer.ingestRemoteEventsJson(container.eventStore.pendingEventsJson())
                assertNull(peer.getWatchSource(created.id))
            }
        }

    @Test
    fun `removing a source that is already gone writes nothing`() =
        withFixture(T0) {
            val queued = pendingEventCount()

            container.watchSources.remove("nope")

            assertEquals(queued, pendingEventCount())
        }
}
