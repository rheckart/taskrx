package com.taskrx.mobile.sync

import com.taskrx.core.domain.Notice
import com.taskrx.core.domain.ReminderInstance
import com.taskrx.core.events.EventStore
import com.taskrx.core.sync.SyncBadge
import com.taskrx.core.sync.SyncWorkerStatus
import com.taskrx.core.sync.backoffMillis
import com.taskrx.core.sync.syncBadge
import com.taskrx.mobile.auth.AuthGateway
import com.taskrx.mobile.auth.AuthStatus
import com.taskrx.mobile.data.WatchSourcesRepository
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

/** Result of a periodic [BackgroundPullWorker] pull. */
enum class BackgroundPull { Done, SignedOut, NotReady, Failed }

/**
 * Coordinates end-to-end encrypted event sync against `taskrx-relay`:
 * - pushes local unpushed events (`EventStore.pendingEventsJson` -> `POST /v1/events`)
 * - pulls missed server deltas (`GET /v1/events?after=<seq>&limit=200`)
 * - subscribes to live SSE deltas (`/v1/stream?after=<seq>`) with exponential backoff
 * - publishes our mailbox X25519 pubkey + watched email addresses (`PUT /v1/mailbox/config`)
 * - diffs before/after projection state on accepted remote events and notifies Android schedulers
 */
class RelaySyncCoordinator(
    private val scope: CoroutineScope,
    private val auth: AuthGateway,
    private val tokenProvider: () -> String?,
    private val eventStoreProvider: () -> EventStore,
    private val watchSourcesProvider: () -> WatchSourcesRepository,
    private val relay: RelayTransport,
    private val connectivity: Connectivity,
    private val onNoticesApplied: suspend (List<Notice>) -> Unit = {},
    private val onScheduleApplied: suspend () -> Unit = {},
    private val onAnswersApplied: suspend (List<ReminderInstance>) -> Unit = {},
) {
    private val syncMutex = Mutex()
    private val reconnectTrigger = MutableStateFlow(0L)
    private val pushSignal = Channel<Unit>(Channel.CONFLATED)

    private var workerStatus: SyncWorkerStatus = SyncWorkerStatus.Idle
    private var lastSyncedMailbox: Pair<String, List<String>>? = null
    private var started = false
    private var loopJob: Job? = null

    private val mutablePendingCount = MutableStateFlow(safePendingCount())
    val pendingCount: StateFlow<Long> = mutablePendingCount

    private val mutableLastError = MutableStateFlow<String?>(null)
    val lastError: StateFlow<String?> = mutableLastError

    private val mutableBadge = MutableStateFlow(computeBadge())
    val badge: StateFlow<SyncBadge> = mutableBadge

    private val mutableSyncVersion = MutableStateFlow(0L)
    val syncVersion: StateFlow<Long> = mutableSyncVersion

    fun start() {
        if (started) return
        started = true
        loopJob =
            scope.launch {
                combine(auth.status, connectivity.connected, reconnectTrigger) { status, _, _ ->
                    status to connectivity.isConnected()
                }.collectLatest { (status, online) ->
                    refreshState()
                    if (status !is AuthStatus.SignedIn) {
                        workerStatus = SyncWorkerStatus.Idle
                        mutableLastError.value = null
                        lastSyncedMailbox = null
                        refreshState()
                        return@collectLatest
                    }
                    if (!online) {
                        workerStatus = SyncWorkerStatus.Offline
                        refreshState()
                        return@collectLatest
                    }
                    runConnectedSession(status.userId)
                }
            }
    }

    /** Stops the reactive sync loop (primarily for tests shutting down containers). */
    fun stop() {
        loopJob?.cancel()
        loopJob = null
        started = false
    }

    /** Runs a push + pull pass when the app returns to the foreground. */
    fun onForeground() {
        refreshState()
        if (!started) return
        val status = auth.status.value
        if (status !is AuthStatus.SignedIn || !connectivity.isConnected()) return
        scope.launch { syncNow() }
    }

    /** Prompts a push + pull pass when online and signed in; returns true if sync completed cleanly. */
    suspend fun syncNow(): Boolean = pullOnce() == BackgroundPull.Done

    /** Refreshes the pending badge after a local mutation and triggers immediate push if connected. */
    fun notifyLocalWrite() {
        refreshState()
        if (started) {
            pushSignal.trySend(Unit)
        }
    }

    /** Reset tracked mailbox config (e.g. after switching master recovery key) and sync from seq 0. */
    fun onStoreReopened() {
        lastSyncedMailbox = null
        refreshState()
        if (started) {
            reconnectTrigger.value = reconnectTrigger.value + 1L
        }
    }

    /** Runs one push + paginated pull + mailbox config pass for [BackgroundPullWorker] or [syncNow]. */
    suspend fun pullOnce(): BackgroundPull {
        val status = auth.status.value
        if (status !is AuthStatus.SignedIn) {
            refreshState()
            return BackgroundPull.SignedOut
        }
        val token = tokenProvider()
        if (token.isNullOrBlank()) {
            refreshState()
            return BackgroundPull.NotReady
        }
        if (!connectivity.isConnected()) {
            workerStatus = SyncWorkerStatus.Offline
            refreshState()
            return BackgroundPull.NotReady
        }
        return try {
            syncMutex.withLock {
                syncStepLocked(status.userId, token)
            }
            BackgroundPull.Done
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            workerStatus = SyncWorkerStatus.Error
            mutableLastError.value = e.message ?: "Sync failed"
            refreshState()
            BackgroundPull.Failed
        }
    }

    private suspend fun runConnectedSession(userId: String) =
        coroutineScope {
            val pushJob =
                launch {
                    pushSignal.receiveAsFlow().collect {
                        val token = tokenProvider() ?: return@collect
                        if (!connectivity.isConnected() || auth.status.value != AuthStatus.SignedIn(userId)) {
                            return@collect
                        }
                        try {
                            syncMutex.withLock {
                                pushPendingLocked(token)
                                syncMailboxConfigLocked(userId, token)
                                workerStatus = SyncWorkerStatus.Idle
                                mutableLastError.value = null
                                refreshState()
                            }
                        } catch (e: CancellationException) {
                            throw e
                        } catch (e: Exception) {
                            workerStatus = SyncWorkerStatus.Error
                            mutableLastError.value = e.message ?: "Push failed"
                            refreshState()
                        }
                    }
                }
            try {
                var failures = 0
                while (isActive && auth.status.value == AuthStatus.SignedIn(userId) && connectivity.isConnected()) {
                    val token = tokenProvider()
                    if (token.isNullOrBlank()) {
                        delay(500L)
                        continue
                    }
                    try {
                        syncMutex.withLock {
                            syncStepLocked(userId, token)
                        }
                        failures = 0
                        val afterSeq = eventStoreProvider().lastServerSeq() ?: 0L
                        relay.streamDeltas(token, afterSeq) { wireEventJson, seq ->
                            syncMutex.withLock {
                                ingestAndDiffLocked(userId, "[$wireEventJson]", seq)
                                pushPendingLocked(token)
                                syncMailboxConfigLocked(userId, token)
                                workerStatus = SyncWorkerStatus.Idle
                                mutableLastError.value = null
                                refreshState()
                            }
                        }
                        delay(backoffMillis(0))
                    } catch (e: CancellationException) {
                        throw e
                    } catch (e: Exception) {
                        failures += 1
                        workerStatus = SyncWorkerStatus.Error
                        mutableLastError.value = e.message ?: "Sync connection error"
                        refreshState()
                        delay(backoffMillis(failures - 1))
                    }
                }
            } finally {
                pushJob.cancel()
            }
        }

    private suspend fun syncStepLocked(userId: String, token: String) {
        workerStatus = SyncWorkerStatus.Syncing
        refreshState()

        pushPendingLocked(token)

        val store = eventStoreProvider()
        val needsBackfill = store.metaGet(META_SYNC_CURSOR_BACKFILL_V1) != "1"
        if (needsBackfill && (store.lastServerSeq() ?: 0L) > 0L) {
            // Self-heal devices upgraded from v0.15.0 whose pull cursor skipped events on push or multi-page pull.
            store.setLastServerSeq(0L)
        }

        var cursor = store.lastServerSeq() ?: 0L
        var pages = 0
        var completedAllPages = false
        while (pages < MAX_PULL_PAGES) {
            val page = relay.pullEvents(token, after = cursor, limit = RelayTransport.DEFAULT_PULL_LIMIT)
            val pageSeq =
                page.pageMaxSeq
                    ?: if (!page.hasMore && page.eventCount == 0) page.latestSeq else null
            ingestAndDiffLocked(userId, page.eventsJson, pageSeq)
            val nextCursor = eventStoreProvider().lastServerSeq() ?: cursor
            pages += 1
            if (!page.hasMore) {
                completedAllPages = true
                break
            }
            if (nextCursor <= cursor) {
                break
            }
            cursor = nextCursor
        }
        if (needsBackfill && completedAllPages) {
            eventStoreProvider().metaSet(META_SYNC_CURSOR_BACKFILL_V1, "1")
        }

        syncMailboxConfigLocked(userId, token)

        workerStatus = SyncWorkerStatus.Idle
        mutableLastError.value = null
        refreshState()
    }

    private suspend fun pushPendingLocked(token: String) {
        val store = eventStoreProvider()
        val pendingJson = store.pendingEventsJson()
        if (pendingJson == "[]" || pendingJson.isBlank()) return
        val pushed = relay.pushEvents(token, pendingJson)
        store.markPushedJson(pushed.acksJson)
    }

    private suspend fun syncMailboxConfigLocked(userId: String, token: String) {
        val store = eventStoreProvider()
        val pubkey = store.mailboxPubkeyBase64()
        val emails = watchSourcesProvider().watchedEmails(userId)
        val config = pubkey to emails
        if (lastSyncedMailbox == config) return
        relay.putMailboxConfig(token, pubkey, emails)
        lastSyncedMailbox = config
    }

    private suspend fun ingestAndDiffLocked(
        userId: String,
        wireEventsArrayJson: String,
        latestSeq: Long?,
    ) {
        val store = eventStoreProvider()
        val beforeProfiles = store.listProfiles(userId, includeArchived = true).associateBy { it.id }
        val beforeReminders = store.listReminders(userId, kind = null, includeInactive = true).associateBy { it.id }
        val beforeSpacingRules = store.listSpacingRules(userId, profileId = null, includeInactive = true).associateBy { it.id }
        val beforePlans = store.listPlans(userId, profileId = null, includeInactive = true).associateBy { it.id }
        val beforeInstances =
            store.listInstances(userId, null, null, null, null, null).associateBy { it.id }
        val beforeNotices = store.listNotices(userId, resolution = null).associateBy { it.id }

        val report = store.ingestRemoteEventsJson(wireEventsArrayJson)
        val currentSeq = store.lastServerSeq() ?: 0L
        val maxSeq = maxOf(currentSeq, latestSeq ?: 0L, report.highestServerSeq ?: 0L)
        if (maxSeq > currentSeq) {
            store.setLastServerSeq(maxSeq)
        }

        if (report.accepted <= 0) return

        mutableSyncVersion.value = mutableSyncVersion.value + 1L

        val afterProfiles = store.listProfiles(userId, includeArchived = true).associateBy { it.id }
        val afterReminders = store.listReminders(userId, kind = null, includeInactive = true).associateBy { it.id }
        val afterSpacingRules = store.listSpacingRules(userId, profileId = null, includeInactive = true).associateBy { it.id }
        val afterPlans = store.listPlans(userId, profileId = null, includeInactive = true).associateBy { it.id }
        val afterInstances =
            store.listInstances(userId, null, null, null, null, null)
        val afterNotices = store.listNotices(userId, resolution = null)

        val changedNotices = afterNotices.filter { beforeNotices[it.id] != it }
        if (changedNotices.isNotEmpty()) {
            onNoticesApplied(changedNotices)
        }

        val changedInstances = afterInstances.filter { beforeInstances[it.id] != it }
        if (changedInstances.isNotEmpty()) {
            onAnswersApplied(changedInstances)
        }

        if (
            beforeProfiles != afterProfiles ||
            beforeReminders != afterReminders ||
            beforeSpacingRules != afterSpacingRules ||
            beforePlans != afterPlans ||
            changedInstances.isNotEmpty()
        ) {
            onScheduleApplied()
        }
    }

    private fun refreshState() {
        val pending = safePendingCount()
        mutablePendingCount.value = pending
        mutableBadge.value = computeBadge(pending)
    }

    private fun safePendingCount(): Long =
        runCatching { eventStoreProvider().pendingCount() }.getOrDefault(0L)

    private fun computeBadge(pending: Long = safePendingCount()): SyncBadge {
        val signedIn = auth.status.value is AuthStatus.SignedIn
        val connected = connectivity.isConnected()
        val error = mutableLastError.value
        val effectiveWorker =
            when {
                !connected && signedIn -> SyncWorkerStatus.Offline
                error != null && signedIn -> SyncWorkerStatus.Error
                else -> workerStatus
            }
        return syncBadge(
            signedIn = signedIn,
            connected = connected,
            worker = effectiveWorker,
            hasPending = pending > 0L,
            hasStuck = error != null,
        )
    }

    companion object {
        private const val MAX_PULL_PAGES = 50
        internal const val META_SYNC_CURSOR_BACKFILL_V1 = "sync_cursor_backfill_v1"
    }
}
