package com.taskrx.mobile.ui

import android.app.Activity
import android.app.Application
import android.content.ComponentName
import android.content.Intent
import android.content.IntentFilter
import android.speech.RecognizerIntent
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.test.core.app.ApplicationProvider
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.dailyTimes
import com.taskrx.mobile.Fixture
import com.taskrx.mobile.USER
import com.taskrx.mobile.ui.add.AddContent
import com.taskrx.mobile.ui.add.AddViewModel
import com.taskrx.mobile.ui.add.VoiceIntake
import java.time.Instant
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlinx.coroutines.runBlocking
import org.junit.Rule
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows

private val NOW = Instant.parse("2026-01-15T12:00:00Z").toEpochMilli()

@RunWith(RobolectricTestRunner::class)
class VoiceIntakeTest {
    @get:Rule val compose = createComposeRule()

    @Test
    fun `buildRecognizerIntent targets ACTION_RECOGNIZE_SPEECH with free-form model`() {
        val intent = VoiceIntake.buildRecognizerIntent("Speak now")

        assertEquals(RecognizerIntent.ACTION_RECOGNIZE_SPEECH, intent.action)
        assertEquals(
            RecognizerIntent.LANGUAGE_MODEL_FREE_FORM,
            intent.getStringExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL),
        )
        assertEquals("Speak now", intent.getStringExtra(RecognizerIntent.EXTRA_PROMPT))
        assertEquals(1, intent.getIntExtra(RecognizerIntent.EXTRA_MAX_RESULTS, 0))
    }

    @Test
    fun `extractTranscript returns first non-blank result on RESULT_OK and null otherwise`() {
        val okIntent =
            Intent().apply {
                putStringArrayListExtra(
                    RecognizerIntent.EXTRA_RESULTS,
                    arrayListOf("   ", "  atorvastatin 20mg every morning  "),
                )
            }
        assertEquals("atorvastatin 20mg every morning", VoiceIntake.extractTranscript(Activity.RESULT_OK, okIntent))
        assertNull(VoiceIntake.extractTranscript(Activity.RESULT_CANCELED, okIntent))
        assertNull(VoiceIntake.extractTranscript(Activity.RESULT_OK, null))
        assertNull(
            VoiceIntake.extractTranscript(
                Activity.RESULT_OK,
                Intent().apply { putStringArrayListExtra(RecognizerIntent.EXTRA_RESULTS, arrayListOf("   ")) },
            ),
        )
    }

    @Test
    fun `isAvailable detects missing speech recognizer and becomes true when registered`() {
        val app = ApplicationProvider.getApplicationContext<Application>()
        assertFalse(VoiceIntake.isAvailable(app))

        val component = ComponentName("com.example.speech", "com.example.speech.RecognizerActivity")
        val pm = Shadows.shadowOf(app.packageManager)
        pm.addActivityIfNotPresent(component)
        val filter =
            IntentFilter(RecognizerIntent.ACTION_RECOGNIZE_SPEECH).apply {
                addCategory(Intent.CATEGORY_DEFAULT)
            }
        pm.addIntentFilterForActivity(component, filter)

        assertTrue(VoiceIntake.isAvailable(app))
    }

    @Test
    fun `applyVoiceTranscript routes straight into ReminderParser preview without saving`() =
        withUi(NOW) {
            val vm = AddViewModel(container)

            vm.applyVoiceTranscript("atorvastatin 20mg every morning with food")

            val state = vm.state.value
            val draft = assertNotNull(state.draft)
            assertTrue(state.understood)
            assertTrue(state.fromVoice)
            assertNull(state.voiceMessage)
            assertEquals(ReminderKind.Medication, draft.kind)
            assertEquals("atorvastatin", draft.name)
            assertEquals("20mg", draft.dosage)
            assertEquals("with food", draft.instructions)
            assertEquals(dailyTimes(listOf("08:00")), draft.schedule)
            assertTrue(container.reminders.list(USER, includeInactive = true).isEmpty())
        }

    @Test
    fun `blank transcript and unavailable recognizer surface clear messages without crashing`() =
        withUi(NOW) {
            val vm = AddViewModel(container)

            vm.applyVoiceTranscript("   ")
            assertNull(vm.state.value.draft)
            assertNotNull(vm.state.value.voiceMessage)

            vm.onVoiceUnavailable()
            assertTrue(vm.state.value.voiceMessage!!.contains("isn’t available", ignoreCase = true))

            vm.setPhrase("call pharmacy friday 2pm")
            assertNull(vm.state.value.voiceMessage)
            assertFalse(vm.state.value.fromVoice)
        }

    @Test
    fun `AddContent disables voice button and shows fallback hint when recognizer is unavailable`() {
        val fx = Fixture(NOW)
        try {
            fx.container.notifications.currentUser.set(USER)
            val vm = AddViewModel(fx.container)
            compose.setContent {
                TaskRxTheme {
                    val state by vm.state.collectAsState()
                    AddContent(state, vm, now = { NOW }, voiceAvailable = false)
                }
            }

            compose.onNodeWithTag("voice_input_button").assertIsNotEnabled()
            compose.onNodeWithText("Voice input isn’t available on this device", substring = true).assertExists()
        } finally {
            fx.close()
        }
    }

    @Test
    fun `AddContent voice action triggers launcher and parsed transcript opens preview for confirmation`() {
        val fx = Fixture(NOW)
        try {
            fx.container.notifications.currentUser.set(USER)
            val vm = AddViewModel(fx.container)
            var launched = 0
            compose.setContent {
                TaskRxTheme {
                    val state by vm.state.collectAsState()
                    AddContent(
                        state = state,
                        vm = vm,
                        now = { NOW },
                        voiceAvailable = true,
                        onLaunchVoice = {
                            launched++
                            vm.applyVoiceTranscript("call pharmacy friday 2pm")
                        },
                    )
                }
            }

            compose.onNodeWithContentDescription("Voice input").assertIsEnabled().performClick()

            assertEquals(1, launched)
            compose.onNodeWithText("YOU SAID").assertExists()
            compose.onNodeWithText("call pharmacy friday 2pm").assertExists()
            compose.onNodeWithText("Save task").assertExists()
            runBlocking {
                assertTrue(fx.container.reminders.list(USER).isEmpty(), "must wait for person to confirm")
            }
        } finally {
            fx.close()
        }
    }
}
