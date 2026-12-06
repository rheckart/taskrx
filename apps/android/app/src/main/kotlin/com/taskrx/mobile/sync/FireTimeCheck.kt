package com.taskrx.mobile.sync

import android.os.SystemClock
import android.util.Log
import com.taskrx.core.domain.isMomentAnswered
import com.taskrx.core.events.EventStore
import com.taskrx.mobile.auth.AuthGateway
import com.taskrx.mobile.auth.AuthStatus
import com.taskrx.mobile.data.ReminderInstancesRepository
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.withTimeoutOrNull

/** What the check at fire time found. Only [Answered] keeps a dose quiet; every other outcome posts it. */
enum class FireCheck {
    /** Remote deltas confirm this occurrence is already answered elsewhere. */
    Answered,

    /** No answer exists for the moment, or the occurrence is still open. */
    Open,

    /** Nobody is signed in, so there is no relay server to ask. */
    SignedOut,

    /** Kept for compatibility with fire-time exhaustive outcome checks. */
    NotOnServer,

    /** The answer did not come in time. */
    TimedOut,

    /** The check threw: no network, a refused token, a broken store. */
    Failed,

    /** A build with no server. */
    LocalOnly,
}

/**
 * How a dose reads its moment: shares one Relay pull across all alarms firing at the same instant
 * (see [FireGate]).
 */
internal typealias MomentRead = suspend (pull: suspend () -> Unit) -> Unit

/** A read made for this dose alone. */
internal val readAlone: MomentRead = { pull -> pull() }

/**
 * Asks `taskrx-relay`, as a dose's alarm fires, whether that moment was already answered on another
 * device (ADR 0016).
 *
 * Performs one fast `GET /v1/events?after=<lastSeq>&limit=200` pull, ingests any remote events into
 * [EventStore], and then evaluates `isMomentAnswered` from local [ReminderInstancesRepository]
 * state for `(userId, reminderId, scheduledTime)`. Bounded to 4s fail-open by [FireGate].
 */
internal class FireTimeCheck(
    private val auth: AuthGateway,
    private val eventStoreProvider: () -> EventStore,
    private val instancesProvider: () -> ReminderInstancesRepository,
    private val pullLatestEvents: suspend (afterSeq: Long) -> PullEventsResponse,
) {
    suspend fun check(reminderId: String, scheduledTime: Long): FireCheck =
        check(reminderId, scheduledTime, readAlone)

    internal suspend fun check(
        reminderId: String,
        scheduledTime: Long,
        moment: MomentRead,
    ): FireCheck {
        val status = auth.status.first { it !is AuthStatus.Loading }
        if (status !is AuthStatus.SignedIn) return FireCheck.SignedOut
        moment {
            val store = eventStoreProvider()
            var after = store.lastServerSeq() ?: 0L
            var pages = 0
            while (pages < MAX_PAGES) {
                val page = pullLatestEvents(after)
                val report = store.ingestRemoteEventsJson(page.eventsJson)
                val pageSeq =
                    page.pageMaxSeq
                        ?: report.highestServerSeq
                        ?: if (!page.hasMore && page.eventCount == 0) page.latestSeq else null
                val nextSeq = maxOf(after, pageSeq ?: 0L)
                if (nextSeq > after) {
                    store.setLastServerSeq(nextSeq)
                }
                pages += 1
                if (!page.hasMore || nextSeq <= after) break
                after = nextSeq
            }
        }
        val rows = instancesProvider().allForOccurrence(status.userId, reminderId, scheduledTime)
        return if (rows.isNotEmpty() && isMomentAnswered(rows.map { it.status })) {
            FireCheck.Answered
        } else {
            FireCheck.Open
        }
    }

    companion object {
        private const val MAX_PAGES = 5
    }
}

/**
 * The bound on the check at fire time. It fails open (ADR 0016): a check that is slow, throws, or
 * cannot run leaves the dose to post as it always has. A Companion may quiet an alarm only by a
 * positive answer from the server, never by being unreachable.
 */
class FireGate(private val clock: () -> Long = SystemClock::elapsedRealtime) {
    private class Moment(val opened: Long) {
        var read: Deferred<Boolean?>? = null
    }

    private val moments = HashMap<Long, Moment>()

    internal suspend fun decide(
        moment: Long,
        timeoutMs: Long = TIMEOUT_MS,
        check: suspend (MomentRead) -> FireCheck,
    ): FireCheck {
        val entry = open(moment)
        val budget = maxOf(entry.opened + timeoutMs - clock(), LATE_FLOOR_MS)
        val shared: MomentRead = { pull ->
            val ok = start(entry, pull).await() ?: error("the read of $moment was abandoned")
            if (!ok) error("the read of $moment failed")
        }
        val answer =
            work.async {
                try {
                    check(shared)
                } catch (e: CancellationException) {
                    throw e
                } catch (t: Throwable) {
                    Log.w(TAG, "fire-time check failed", t)
                    FireCheck.Failed
                }
            }
        val outcome =
            withTimeoutOrNull(budget) {
                try {
                    answer.await()
                } catch (e: CancellationException) {
                    currentCoroutineContext().ensureActive()
                    FireCheck.Failed
                }
            }
        if (outcome == null) answer.cancel()
        return outcome ?: FireCheck.TimedOut
    }

    @Synchronized
    private fun open(moment: Long): Moment {
        val now = clock()
        val stale = moments.filterValues { now - it.opened >= SHARE_MS }
        for ((key, old) in stale) {
            old.read?.cancel()
            moments.remove(key)
        }
        return moments.getOrPut(moment) { Moment(now) }
    }

    @Synchronized
    private fun start(entry: Moment, pull: suspend () -> Unit): Deferred<Boolean?> =
        entry.read ?: work.async {
            withTimeoutOrNull(SHARE_MS) {
                pull()
                true
            }
        }.also { entry.read = it }

    companion object {
        const val TIMEOUT_MS = 4_000L
        const val SHARE_MS = 30_000L
        const val LATE_FLOOR_MS = 250L
        val process = FireGate()
        private val work = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    }
}

private const val TAG = "alarm"
