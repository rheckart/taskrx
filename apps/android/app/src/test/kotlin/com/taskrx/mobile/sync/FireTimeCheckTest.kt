package com.taskrx.mobile.sync

import com.taskrx.core.domain.InstanceStatus
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.instanceIdFor
import com.taskrx.core.domain.onceTimes
import com.taskrx.core.events.AnswerOccurrenceInput
import com.taskrx.core.events.EventStore
import com.taskrx.mobile.Fixture
import com.taskrx.mobile.USER
import com.taskrx.mobile.auth.AuthStatus
import com.taskrx.mobile.auth.FakeAuth
import com.taskrx.mobile.data.CreateReminderInput
import com.taskrx.mobile.withFixture
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

private const val AT = 1_780_000_100_000L

@RunWith(RobolectricTestRunner::class)
class FireTimeCheckTest {
    private val pullCalls = mutableListOf<Long>()
    private val serverEvents = mutableListOf<String>()

    private fun Fixture.peerAnswer(
        reminderId: String = "med",
        status: InstanceStatus = InstanceStatus.Completed,
        scheduledTime: Long = AT,
        seq: Long = serverEvents.size + 1L,
    ) {
        EventStore.openInMemory(recoveryKey, "desktop-device").use { peer ->
            peer.answerOccurrence(
                AnswerOccurrenceInput(
                    instanceId = instanceIdFor(reminderId, scheduledTime),
                    reminderId = reminderId,
                    userId = USER,
                    reminderKind = ReminderKind.Medication,
                    scheduledTime = scheduledTime,
                    status = status,
                    completedAt = if (status == InstanceStatus.Completed) AT + 5_000L else null,
                    snoozedUntil = if (status == InstanceStatus.Snoozed) AT + 300_000L else null,
                    snoozeCountDelta = if (status == InstanceStatus.Snoozed) 1 else 0,
                    notes = null,
                    createdAt = AT,
                    updatedAt = AT + 5_000L,
                ),
                AT + 5_000L,
            )
            val wire = Json.parseToJsonElement(peer.pendingEventsJson()).jsonArray.single().jsonObject
            val stamped = kotlinx.serialization.json.JsonObject(wire + ("serverSeq" to kotlinx.serialization.json.JsonPrimitive(seq)))
            serverEvents += stamped.toString()
        }
    }

    private suspend fun Fixture.runCheck(
        reminderId: String = "med",
        auth: FakeAuth = FakeAuth(initial = AuthStatus.SignedIn(USER), userId = USER),
    ): FireCheck {
        if (container.reminders.get("med") == null) {
            container.reminders.create(CreateReminderInput(id = "med", userId = USER, kind = ReminderKind.Medication, name = "Metformin", schedule = onceTimes(AT)))
        }
        return FireTimeCheck(
            auth = auth,
            eventStoreProvider = { container.eventStore },
            instancesProvider = { container.instances },
            pullLatestEvents = { after ->
                pullCalls += after
                val fresh = serverEvents.filter {
                    val obj = Json.parseToJsonElement(it).jsonObject
                    obj["serverSeq"].toString().toLong() > after
                }
                val latest = fresh.maxOfOrNull { Json.parseToJsonElement(it).jsonObject["serverSeq"].toString().toLong() } ?: after
                PullEventsResponse(
                    eventsJson = "[${fresh.joinToString(",")}]",
                    eventCount = fresh.size,
                    latestSeq = latest,
                    hasMore = false,
                )
            },
        ).check(reminderId, AT)
    }

    @Test
    fun `a dose answered Completed on another device stays quiet after pulling Relay events`() =
        withFixture(AT) {
            container.eventStore.setLastServerSeq(10L)
            peerAnswer(status = InstanceStatus.Completed, seq = 11L)

            val verdict = runCheck()

            assertEquals(FireCheck.Answered, verdict)
            assertEquals(listOf(10L), pullCalls)
            assertEquals(11L, container.eventStore.lastServerSeq())
        }

    @Test
    fun `a skip on another device is also treated as answered`() =
        withFixture(AT) {
            peerAnswer(status = InstanceStatus.Skipped, seq = 1L)

            assertEquals(FireCheck.Answered, runCheck())
        }

    @Test
    fun `no row, pending, snooze, or missed leaves the moment open`() =
        withFixture(AT) {
            assertEquals(FireCheck.Open, runCheck())

            serverEvents.clear()
            peerAnswer(reminderId = "med-p", status = InstanceStatus.Pending, seq = 1L)
            container.reminders.create(CreateReminderInput(id = "med-p", userId = USER, kind = ReminderKind.Medication, name = "Med P", schedule = onceTimes(AT)))
            assertEquals(FireCheck.Open, runCheck("med-p"))

            serverEvents.clear()
            peerAnswer(reminderId = "med-s", status = InstanceStatus.Snoozed, seq = 2L)
            container.reminders.create(CreateReminderInput(id = "med-s", userId = USER, kind = ReminderKind.Medication, name = "Med S", schedule = onceTimes(AT)))
            assertEquals(FireCheck.Open, runCheck("med-s"))

            serverEvents.clear()
            peerAnswer(reminderId = "med-m", status = InstanceStatus.Missed, seq = 3L)
            container.reminders.create(CreateReminderInput(id = "med-m", userId = USER, kind = ReminderKind.Medication, name = "Med M", schedule = onceTimes(AT)))
            assertEquals(FireCheck.Open, runCheck("med-m"))
        }

    @Test
    fun `another reminder answered at the same instant leaves this one open`() =
        withFixture(AT) {
            peerAnswer(reminderId = "other", status = InstanceStatus.Completed, seq = 1L)

            assertEquals(FireCheck.Open, runCheck("med"))
        }

    @Test
    fun `signed out makes no Relay pull`() =
        withFixture(AT) {
            peerAnswer(status = InstanceStatus.Completed, seq = 1L)

            val verdict = runCheck(auth = FakeAuth(initial = AuthStatus.SignedOut, userId = USER))

            assertEquals(FireCheck.SignedOut, verdict)
            assertTrue(pullCalls.isEmpty())
        }

    @Test
    fun `two reminders due at one instant share one pull through FireGate`() =
        withFixture(AT) {
            container.reminders.create(CreateReminderInput(id = "med", userId = USER, kind = ReminderKind.Medication, name = "Metformin", schedule = onceTimes(AT)))
            container.reminders.create(CreateReminderInput(id = "other", userId = USER, kind = ReminderKind.Medication, name = "Lisinopril", schedule = onceTimes(AT)))
            peerAnswer(reminderId = "med", status = InstanceStatus.Completed, seq = 1L)
            peerAnswer(reminderId = "other", status = InstanceStatus.Pending, seq = 2L)

            val check =
                FireTimeCheck(
                    auth = FakeAuth(initial = AuthStatus.SignedIn(USER), userId = USER),
                    eventStoreProvider = { container.eventStore },
                    instancesProvider = { container.instances },
                    pullLatestEvents = { after ->
                        pullCalls += after
                        PullEventsResponse("[${serverEvents.joinToString(",")}]", serverEvents.size, 2L, hasMore = false)
                    },
                )
            val gate = FireGate()

            val first = gate.decide(AT) { moment -> check.check("med", AT, moment) }
            val second = gate.decide(AT) { moment -> check.check("other", AT, moment) }

            assertEquals(FireCheck.Answered, first)
            assertEquals(FireCheck.Open, second)
            assertEquals(1, pullCalls.size)
        }

    @Test
    fun `multi-page fire-time pull uses pageMaxSeq even when global latestSeq exceeds page 1`() =
        withFixture(AT) {
            peerAnswer(reminderId = "other", status = InstanceStatus.Pending, seq = 1L)
            peerAnswer(reminderId = "med", status = InstanceStatus.Completed, seq = 2L)
            container.reminders.create(CreateReminderInput(id = "med", userId = USER, kind = ReminderKind.Medication, name = "Metformin", schedule = onceTimes(AT)))

            val verdict =
                FireTimeCheck(
                    auth = FakeAuth(initial = AuthStatus.SignedIn(USER), userId = USER),
                    eventStoreProvider = { container.eventStore },
                    instancesProvider = { container.instances },
                    pullLatestEvents = { after ->
                        pullCalls += after
                        val match =
                            serverEvents.filter {
                                val seq = Json.parseToJsonElement(it).jsonObject["serverSeq"].toString().toLong()
                                seq > after
                            }
                        val page = match.take(1)
                        val pageMax = page.maxOfOrNull { Json.parseToJsonElement(it).jsonObject["serverSeq"].toString().toLong() }
                        PullEventsResponse(
                            eventsJson = "[${page.joinToString(",")}]",
                            eventCount = page.size,
                            latestSeq = 2L,
                            hasMore = match.size > 1,
                            pageMaxSeq = pageMax,
                        )
                    },
                ).check("med", AT)

            assertEquals(listOf(0L, 1L), pullCalls)
            assertEquals(FireCheck.Answered, verdict)
            assertEquals(2L, container.eventStore.lastServerSeq())
        }
}
