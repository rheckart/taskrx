package com.taskrx.mobile

import android.content.Intent
import android.Manifest
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.lifecycleScope
import androidx.lifecycle.viewmodel.initializer
import androidx.lifecycle.viewmodel.viewModelFactory
import com.taskrx.mobile.harness.DeviceHarness
import com.taskrx.mobile.notifications.PromptHost
import com.taskrx.mobile.ui.TaskRxApp
import com.taskrx.mobile.ui.notices.ShareIntake
import com.taskrx.mobile.ui.notices.ShareIntakeHolder
import com.taskrx.mobile.ui.resolveDarkTheme
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import android.util.Log

class MainActivity : ComponentActivity() {
    private val container get() = (application as TaskRxApplication).container

    private val shareIntake: ShareIntake
        get() =
            ViewModelProvider(this, viewModelFactory { initializer { ShareIntakeHolder() } })[ShareIntakeHolder::class.java]
                .intake

    private val notificationPrompt =
        registerForActivityResult(ActivityResultContracts.RequestPermission()) {
            container.notifications.permissions.onPromptResult()
            container.notifications.onForeground()
        }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        // Makes the local user durable so the boot receiver re-arms for them before anyone
        // has signed in; signing in replaces it with the Relay user id (see Session).
        container.session.start()
        // A launch link only runs on a fresh start: a recreated activity (process death, rotation)
        // is handed the ORIGINAL intent again, and replaying a harness write would run it twice.
        if (savedInstanceState != null || !DeviceHarness.handle(this, container, intent)) container.notifications.taps.handle(intent)
        // A share is only read on a fresh start: a recreated activity is handed the original
        // intent again, and offering it twice would open the intake screen a second time.
        if (savedInstanceState == null) shareIntake.offer(intent)
        setContent {
            val themeMode by container.settings.themeMode.collectAsState()
            val dark = resolveDarkTheme(themeMode, isSystemInDarkTheme())
            DisposableEffect(dark) {
                val style =
                    if (dark) {
                        SystemBarStyle.dark(android.graphics.Color.TRANSPARENT)
                    } else {
                        SystemBarStyle.light(android.graphics.Color.TRANSPARENT, android.graphics.Color.TRANSPARENT)
                    }
                enableEdgeToEdge(statusBarStyle = style, navigationBarStyle = style)
                onDispose {}
            }
            TaskRxApp(container, shareIntake = shareIntake)
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        if (!DeviceHarness.handle(this, container, intent)) container.notifications.taps.handle(intent)
        shareIntake.offer(intent)
    }

    override fun onStart() {
        super.onStart()
        container.notifications.platform.host = PromptHost { notificationPrompt.launch(Manifest.permission.POST_NOTIFICATIONS) }
    }

    override fun onResume() {
        super.onResume()
        // Every foreground: re-read the permissions (the prompt itself is once per run)
        // and bring the armed notifications in line with the store.
        container.notifications.onForeground()
        sweepMissed()
        container.sync?.onForeground()
    }

    /**
     * On every foreground, so a moment that ran out of time reads as Missed whichever
     * screen the person lands on (the Today screen also sweeps, after it has drawn the
     * day). The runner serializes, so the second of the two finds nothing to do.
     */
    private fun sweepMissed() {
        lifecycleScope.launch {
            try {
                container.sweep.run(container.session.userId, container.clock())
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                Log.e("sweep", "missed sweep failed", e)
            }
        }
    }

    override fun onStop() {
        container.notifications.platform.host = null
        super.onStop()
    }
}
