package com.taskrx.mobile.harness

import android.app.NotificationManager
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.util.Log
import androidx.sqlite.db.SupportSQLiteDatabase
import androidx.sqlite.db.SupportSQLiteOpenHelper
import androidx.sqlite.db.framework.FrameworkSQLiteOpenHelperFactory
import com.taskrx.mobile.AppContainer
import com.taskrx.mobile.notifications.TapHandler
import java.time.ZoneId
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch

/**
 * The hidden adb harness entry: `taskrx:///harness/<action>/<id>/<delayMs>/<nonce>`, driven
 * by `apps/android/scripts/notification-harness.sh` through `adb shell am start`.
 *
 * Debug-only; `src/release` contains an inert stand-in returning `false`.
 */
object DeviceHarness {
    const val TAG = "TaskRxHarness"
    private const val HARNESS = "harness"

    internal var scope: CoroutineScope = CoroutineScope(SupervisorJob() + Dispatchers.Default)

    @Volatile internal var lastJob: Job? = null

    private var lastKey: String? = null

    fun handle(context: Context, container: AppContainer, intent: Intent?): Boolean {
        val uri = intent?.data ?: return false
        if (intent.action != Intent.ACTION_VIEW || uri.scheme != "taskrx") return false

        val path = uri.pathSegments
        val segments =
            when {
                uri.host == HARNESS -> path
                path.firstOrNull() == HARNESS -> path.drop(1)
                else -> return openAnswerLink(container, uri, path)
            }

        val key = segments.joinToString("/")
        synchronized(this) {
            if (key == lastKey) return true
            lastKey = key
        }
        val spec = parseHarnessSpec(segments, System.currentTimeMillis())
        Log.i(TAG, "[harness] action=${spec.action.wire} key=$key")
        val runner = HarnessRunner(depsFor(context, container))
        lastJob =
            scope.launch {
                try {
                    Log.i(TAG, "[harness] result: ${runner.run(spec)}")
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    Log.i(TAG, "[harness] error: ${e.message ?: e.javaClass.simpleName}")
                }
            }
        return true
    }

    private fun openAnswerLink(container: AppContainer, uri: Uri, path: List<String>): Boolean {
        if (path.joinToString("/") != "dose/log") return false
        val press =
            Intent(TapHandler.ACTION_TAP)
                .putExtra(TapHandler.EXTRA_REMINDER_ID, uri.getQueryParameter(TapHandler.EXTRA_REMINDER_ID))
                .putExtra(TapHandler.EXTRA_LEGACY_MEDICATION_ID, uri.getQueryParameter(TapHandler.EXTRA_LEGACY_MEDICATION_ID))
                .putExtra(TapHandler.EXTRA_SCHEDULED_TIME, uri.getQueryParameter(TapHandler.EXTRA_SCHEDULED_TIME))
        container.notifications.taps.handle(press)
        return true
    }

    private fun depsFor(context: Context, container: AppContainer): HarnessDeps {
        var probeHelper: SupportSQLiteOpenHelper? = null
        return HarnessDeps(
            eventStore = { container.eventStore },
            reminders = container.reminders,
            instances = container.instances,
            scheduler = container.notifications.scheduler,
            medication = container.notifications.medicationGateway,
            tasks = container.notifications.taskGateway,
            permissions = container.notifications.platform,
            userId = { container.session.userId },
            signedInUserId = { container.session.signedInUserId },
            clock = container.clock,
            zone = { ZoneId.systemDefault() },
            cancelPosted = { context.getSystemService(NotificationManager::class.java).cancelAll() },
            syncStatus = { container.sync?.badge?.value?.name?.lowercase() ?: "local_only" },
            watchSources = container.watchSources,
            noticeIntake = container.noticeIntake,
            probeDb = {
                val helper =
                    probeHelper
                        ?: FrameworkSQLiteOpenHelperFactory().create(
                            SupportSQLiteOpenHelper.Configuration.builder(context.applicationContext)
                                .name("harness_probe.db")
                                .callback(
                                    object : SupportSQLiteOpenHelper.Callback(1) {
                                        override fun onCreate(db: SupportSQLiteDatabase) = Unit

                                        override fun onUpgrade(
                                            db: SupportSQLiteDatabase,
                                            oldVersion: Int,
                                            newVersion: Int,
                                        ) = Unit
                                    },
                                ).build(),
                        ).also { probeHelper = it }
                helper.writableDatabase
            },
        )
    }

    /** Forgets the previous link, so a test can send the same one twice. */
    internal fun reset() {
        synchronized(this) { lastKey = null }
        lastJob = null
    }
}
