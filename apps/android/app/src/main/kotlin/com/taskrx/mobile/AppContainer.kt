package com.taskrx.mobile

import android.content.Context
import androidx.work.WorkManager
import com.taskrx.core.domain.DEFAULT_PROFILE_ID
import com.taskrx.core.domain.Profile
import com.taskrx.core.domain.scheduleToEventJson
import com.taskrx.core.events.EventStore
import com.taskrx.core.events.RecoveryKeys
import com.taskrx.mobile.adherence.AdherenceReader
import com.taskrx.mobile.appointments.DoctorContactsStore
import com.taskrx.mobile.auth.AuthGateway
import com.taskrx.mobile.auth.LocalOnlyAuth
import com.taskrx.mobile.auth.RelayAuthGateway
import com.taskrx.mobile.batch.BatchAnswers
import com.taskrx.mobile.catchup.CatchUpReader
import com.taskrx.mobile.data.Clock
import com.taskrx.mobile.data.IdGenerator
import com.taskrx.mobile.data.LocalAdoption
import com.taskrx.mobile.data.MasterKeyStore
import com.taskrx.mobile.data.NoticesRepository
import com.taskrx.mobile.data.PlansRepository
import com.taskrx.mobile.data.ProfilesRepository
import com.taskrx.mobile.data.RandomUuid
import com.taskrx.mobile.data.ReminderInstancesRepository
import com.taskrx.mobile.data.RemindersRepository
import com.taskrx.mobile.data.RoomToEventStoreMigrator
import com.taskrx.mobile.data.SpacingRulesRepository
import com.taskrx.mobile.data.SystemClock
import com.taskrx.mobile.data.TemplatesRepository
import com.taskrx.mobile.data.WatchSourcesRepository
import com.taskrx.mobile.dose.DoseRecorder
import com.taskrx.mobile.images.PillImageRepository
import com.taskrx.mobile.notices.NoticeIntake
import com.taskrx.mobile.notifications.NoticePings
import com.taskrx.mobile.notifications.NotificationsModule
import com.taskrx.mobile.refill.RefillReader
import com.taskrx.mobile.settings.AppSettings
import com.taskrx.mobile.settings.SeenApps
import com.taskrx.mobile.sweep.MissedSweepRunner
import com.taskrx.mobile.sweep.RoomSweepStore
import com.taskrx.mobile.sync.AndroidConnectivity
import com.taskrx.mobile.sync.BackgroundPullWorker
import com.taskrx.mobile.sync.Connectivity
import com.taskrx.mobile.sync.FireTimeCheck
import com.taskrx.mobile.sync.RelayDrugSearch
import com.taskrx.mobile.sync.RelayHttpClient
import com.taskrx.mobile.sync.RelaySyncCoordinator
import com.taskrx.mobile.sync.RelayTransport
import com.taskrx.mobile.ui.components.Toaster
import com.taskrx.mobile.ui.scan.NdcLookupService
import com.taskrx.mobile.ui.scan.OfflineNdcLookup
import com.taskrx.mobile.ui.scan.RelayNdcLookup
import com.taskrx.mobile.ui.search.DrugSearchService
import com.taskrx.mobile.ui.search.OfflineDrugSearch
import com.taskrx.mobile.undo.UndoAnswers
import java.io.File
import java.time.ZoneId
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.add
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/**
 * Manual dependency injection: one object that builds the graph once.
 */
class AppContainer(
    context: Context,
    initialEventStore: EventStore,
    val keyStore: MasterKeyStore = MasterKeyStore.inMemory(),
    val clock: Clock = SystemClock,
    newId: IdGenerator = RandomUuid,
    drugSearch: DrugSearchService? = null,
    ndcLookup: NdcLookupService? = null,
    pillImages: PillImageRepository? = null,
    val auth: AuthGateway = LocalOnlyAuth,
    remote: Remote? = null,
    scope: CoroutineScope = CoroutineScope(SupervisorJob() + Dispatchers.Default),
    private val eventsDbPath: String? = null,
    val appContext: Context = context.applicationContext,
) {
    /** Network configuration for a build pointing at a Relay server. */
    class Remote(
        val relay: RelayTransport,
        val connectivity: Connectivity,
        val tokenProvider: () -> String?,
        val includeFireTimeCheck: Boolean = true,
    )

    @Volatile
    private var activeEventStore: EventStore = initialEventStore

    val eventStore: EventStore
        get() = activeEventStore

    private val onLocalWrite: () -> Unit = { sync?.notifyLocalWrite() }
    private val mutableProfileVersion = MutableStateFlow(0L)
    val profileVersion: StateFlow<Long> = mutableProfileVersion

    val reminders = RemindersRepository(::eventStore, clock, newId, onLocalWrite)
    val profiles =
        ProfilesRepository(
            ::eventStore,
            clock,
            newId,
            onWrite = {
                mutableProfileVersion.value = mutableProfileVersion.value + 1L
                onLocalWrite()
            },
        )
    val instances = ReminderInstancesRepository(::eventStore, clock, onLocalWrite)
    val notices = NoticesRepository(::eventStore, clock, newId, onLocalWrite)
    val watchSources = WatchSourcesRepository(::eventStore, clock, newId, onLocalWrite)
    val spacingRules = SpacingRulesRepository(::eventStore, clock, newId, onLocalWrite)
    val plans = PlansRepository(::eventStore, clock, newId, onLocalWrite)
    val templates = TemplatesRepository(::eventStore, clock, newId, onLocalWrite)

    val noticeIntake =
        NoticeIntake(
            notices,
            watchSources,
            zone = { ZoneId.systemDefault() },
            onStored = { notice -> noticePings.ping(listOf(notice)) },
        )

    val notifications = NotificationsModule(context, reminders, instances, clock, profiles = profiles, spacingRules = spacingRules)
    val sweep = MissedSweepRunner(RoomSweepStore(reminders, instances), onMissed = notifications::dismissMissedMedications)
    val adherence = AdherenceReader(sweep, instances, reminders)
    val catchUp = CatchUpReader(reminders, instances)
    val refills = RefillReader(reminders, newId)
    val noticePings = NoticePings(context, reminders, instances, clock)
    val settings = AppSettings(context)
    val seenApps = SeenApps(context)
    val doctorContacts = DoctorContactsStore(context)

    /** Currently selected profile id in UI (`"self"` by default). */
    val activeProfileId: StateFlow<String> get() = settings.activeProfileId

    /** Returns active profiles, resetting [activeProfileId] to `"self"` if it was archived or removed. */
    suspend fun activeProfiles(userId: String = session.userId): List<Profile> {
        val list = profiles.active(userId)
        val current = settings.activeProfileId.value
        if (list.none { it.id == current }) {
            settings.setActiveProfileId(DEFAULT_PROFILE_ID)
        }
        return list
    }

    val adoption = LocalAdoption(::eventStore, clock, onLocalWrite)

    val session =
        Session(
            current = notifications.currentUser,
            auth = auth,
            adoptLocal = { from, to -> adoption.adopt(from, to) },
            adoptAllOnSignIn = { to -> adoption.adoptAllLegacy(to) },
        )

    val batch =
        BatchAnswers(
            reminders,
            instances,
            clock,
            snoozeMinutes = { settings.snoozeMinutes.value },
            userId = { session.userId },
            armSnooze = notifications.scheduler::snooze,
            rescheduleAfterWrite = notifications::rescheduleAfterWrite,
            dismiss = notifications::dismissPosted,
        )

    val doses =
        DoseRecorder(
            instances,
            userId = { session.userId },
            rescheduleAfterWrite = notifications::rescheduleAfterWrite,
            dismiss = notifications::dismissPosted,
        )

    val undo =
        UndoAnswers(
            reminders,
            instances,
            clock,
            userId = { session.userId },
            cancelSnooze = notifications.scheduler::cancelSnooze,
            rescheduleAfterWrite = notifications::rescheduleAfterWrite,
        )

    val drugSearch: DrugSearchService =
        drugSearch
            ?: remote?.let { r ->
                RelayDrugSearch(
                    relay = r.relay,
                    tokenProvider = r.tokenProvider,
                    online = { session.signedInUserId != null && r.connectivity.isConnected() },
                )
            }
            ?: OfflineDrugSearch

    val ndcLookup: NdcLookupService =
        ndcLookup
            ?: remote?.let { r ->
                RelayNdcLookup(
                    relay = r.relay,
                    tokenProvider = r.tokenProvider,
                    online = { session.signedInUserId != null && r.connectivity.isConnected() },
                )
            }
            ?: OfflineNdcLookup

    val pillImages: PillImageRepository =
        pillImages
            ?: PillImageRepository(
                context = context,
                relay = remote?.relay,
                tokenProvider = remote?.tokenProvider ?: { null },
                online = { remote != null && session.signedInUserId != null && remote.connectivity.isConnected() },
            )

    /** Live sync coordinator. Null in a local-only build. */
    val sync: RelaySyncCoordinator? =
        remote?.let { r ->
            RelaySyncCoordinator(
                scope = scope,
                auth = auth,
                tokenProvider = r.tokenProvider,
                eventStoreProvider = ::eventStore,
                watchSourcesProvider = { watchSources },
                relay = r.relay,
                connectivity = r.connectivity,
                onNoticesApplied = { applied -> noticePings.ping(applied) },
                onScheduleApplied = {
                    mutableProfileVersion.value = mutableProfileVersion.value + 1L
                    runCatching { activeProfiles(session.userId) }
                    notifications.rescheduleAfterWrite(session.userId)
                },
                onAnswersApplied = { answers -> notifications.dismissAnsweredElsewhere(session.userId, answers) },
            )
        }

    /** Asks Relay, as a dose's alarm fires, whether it was answered elsewhere (ADR 0016). Null in a local-only build. */
    internal val fireTimeCheck: FireTimeCheck? =
        remote?.takeIf { it.includeFireTimeCheck }?.let { r ->
            FireTimeCheck(
                auth = auth,
                eventStoreProvider = ::eventStore,
                instancesProvider = { instances },
                pullLatestEvents = { after ->
                    val token = r.tokenProvider() ?: error("Not signed in")
                    r.relay.pullEvents(token, after = after, limit = RelayTransport.DEFAULT_PULL_LIMIT)
                },
            )
        }

    val toaster = Toaster()

    init {
        session.follow(scope) { notifications.onForeground() }
        sync?.start()
    }

    /**
     * Switches the active [EventStore] to [newRecoveryKey] when its mailbox key differs from the
     * currently opened database, backing up the prior SQLite file non-destructively, re-running
     * Room v4 migration if applicable, preserving pre-sign-in local rows, and triggering resync.
     */
    fun reopenEventStore(newRecoveryKey: String) {
        val normalized = newRecoveryKey.trim()
        val targetPubkey = RecoveryKeys.mailboxPubkey(normalized)
        val oldStore = activeEventStore
        if (oldStore.mailboxPubkeyBase64() == targetPubkey) return

        val localSnapshot = extractLocalOnlySnapshotJson(oldStore)
        oldStore.close()

        val reopened =
            if (eventsDbPath != null) {
                val dbFile = File(eventsDbPath)
                if (dbFile.exists()) {
                    dbFile.renameTo(File("$eventsDbPath.bak.${clock()}"))
                    File("$eventsDbPath-wal").delete()
                    File("$eventsDbPath-shm").delete()
                }
                EventStore.open(eventsDbPath, normalized, keyStore.deviceId())
            } else {
                EventStore.openInMemory(normalized, keyStore.deviceId())
            }
        reopened.setLastServerSeq(0L)
        activeEventStore = reopened

        if (eventsDbPath != null) {
            runBlocking(Dispatchers.IO) {
                RoomToEventStoreMigrator(appContext, reopened, clock).migrateIfNeeded()
            }
        }
        if (localSnapshot != null) {
            reopened.importLegacySnapshotJson(localSnapshot, clock())
        }
        sync?.onStoreReopened()
        notifications.onForeground()
    }

    private fun extractLocalOnlySnapshotJson(store: EventStore): String? {
        val local = Session.LOCAL_USER_ID
        val reminders = store.listReminders(local, kind = null, includeInactive = true)
        val instances = store.listInstances(local, null, null, null, null, null)
        val notices = store.listNotices(local, resolution = null)
        val sources = store.listWatchSources(local)
        if (reminders.isEmpty() && instances.isEmpty() && notices.isEmpty() && sources.isEmpty()) {
            return null
        }
        return buildJsonObject {
            put(
                "reminders",
                buildJsonArray {
                    for (r in reminders) {
                        add(
                            buildJsonObject {
                                put("id", r.id)
                                put("userId", r.userId)
                                put("profileId", r.profileId)
                                put("kind", r.kind.wire)
                                put("name", r.name)
                                put("rxcui", store.getReminderRxcui(r.id))
                                put("dosage", r.dosage)
                                put("instructions", r.instructions)
                                put("schedule", scheduleToEventJson(r.schedule))
                                put("timezonePolicy", RemindersRepository.timezonePolicyJson(r.timezonePolicy))
                                put("priority", r.priority.wire)
                                put("tags", buildJsonArray { r.tags.forEach(::add) })
                                put("pillsRemaining", r.pillsRemaining)
                                put("pillsPerDose", r.pillsPerDose)
                                put("refillReminderDays", r.refillReminderDays)
                                put("caregiverIds", buildJsonArray { r.caregiverIds.forEach(::add) })
                                put("active", r.active)
                                put("createdAt", r.createdAt)
                                put("updatedAt", r.updatedAt)
                                put(
                                    "pauses",
                                    buildJsonArray {
                                        for (w in r.pauses) {
                                            add(buildJsonObject { put("from", w.from); w.until?.let { put("until", it) } })
                                        }
                                    },
                                )
                                put(
                                    "overrides",
                                    buildJsonArray {
                                        for (o in r.overrides) {
                                            add(buildJsonObject { put("from", o.from); put("to", o.to); o.noticeId?.let { put("noticeId", it) } })
                                        }
                                    },
                                )
                                put(
                                    "noticeRules",
                                    buildJsonArray {
                                        for (rule in r.noticeRules) {
                                            add(
                                                buildJsonObject {
                                                    put("sourceKind", rule.sourceKind.wire)
                                                    put("sourceValue", rule.sourceValue)
                                                    put("terms", buildJsonArray { rule.terms.forEach(::add) })
                                                },
                                            )
                                        }
                                    },
                                )
                            },
                        )
                    }
                },
            )
            put(
                "instances",
                buildJsonArray {
                    for (i in instances) {
                        add(
                            buildJsonObject {
                                put("id", i.id)
                                put("reminderId", i.reminderId)
                                put("userId", i.userId)
                                put("reminderKind", i.reminderKind.wire)
                                put("scheduledTime", i.scheduledTime)
                                put("status", i.status.wire)
                                put("completedAt", i.completedAt)
                                put("snoozedUntil", i.snoozedUntil)
                                put("snoozeCount", i.snoozeCount)
                                put("notes", i.notes)
                                i.unitsConsumed?.let { put("unitsConsumed", it) }
                                put("createdAt", i.createdAt)
                                put("updatedAt", i.updatedAt)
                            },
                        )
                    }
                },
            )
            put(
                "notices",
                buildJsonArray {
                    for (n in notices) {
                        add(
                            buildJsonObject {
                                put("id", n.id)
                                put("userId", n.userId)
                                put("sourceKind", n.sourceKind.wire)
                                put("sourceValue", n.sourceValue)
                                put("title", n.title)
                                put("sentence", n.sentence)
                                put("receivedAt", n.receivedAt)
                                put("externalId", n.externalId)
                                put("resolution", n.resolution.wire)
                                put("resolvedAt", n.resolvedAt)
                                put("createdAt", n.createdAt)
                                put("updatedAt", n.updatedAt)
                            },
                        )
                    }
                },
            )
            put(
                "watchSources",
                buildJsonArray {
                    for (w in sources) {
                        add(
                            buildJsonObject {
                                put("id", w.id)
                                put("userId", w.userId)
                                put("kind", w.kind.wire)
                                put("value", w.value)
                                put("label", w.label)
                                put("createdAt", w.createdAt)
                                put("updatedAt", w.updatedAt)
                            },
                        )
                    }
                },
            )
        }.toString()
    }

    companion object {
        const val EVENTS_DB_NAME = "events.db"

        fun create(context: Context): AppContainer {
            val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
            val keyStore = MasterKeyStore(context)
            val deviceId = keyStore.deviceId()
            val recoveryKey = keyStore.getOrCreateRecoveryKey()
            val eventsDbPath = File(context.filesDir, EVENTS_DB_NAME).absolutePath
            val eventStore = EventStore.open(eventsDbPath, recoveryKey, deviceId)

            runBlocking(Dispatchers.IO) {
                RoomToEventStoreMigrator(context, eventStore).migrateIfNeeded()
            }

            val relayUrl = BuildConfig.RELAY_URL.trim()
            if (relayUrl.isEmpty()) {
                return AppContainer(
                    context = context,
                    initialEventStore = eventStore,
                    keyStore = keyStore,
                    scope = scope,
                    eventsDbPath = eventsDbPath,
                )
            }

            val transport = RelayHttpClient(relayUrl)
            var containerRef: AppContainer? = null
            val auth =
                RelayAuthGateway(
                    transport = transport,
                    keyStore = keyStore,
                    configured = true,
                    onRecoveryKeyChanged = { key -> containerRef?.reopenEventStore(key) },
                )
            val remote =
                Remote(
                    relay = transport,
                    connectivity = AndroidConnectivity(context),
                    tokenProvider = auth::bearerToken,
                )
            BackgroundPullWorker.schedule(WorkManager.getInstance(context))
            return AppContainer(
                context = context,
                initialEventStore = eventStore,
                keyStore = keyStore,
                auth = auth,
                remote = remote,
                scope = scope,
                eventsDbPath = eventsDbPath,
            ).also { containerRef = it }
        }
    }
}
