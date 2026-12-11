package com.taskrx.mobile.images

import android.app.Application
import android.graphics.Bitmap
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.test.core.app.ApplicationProvider
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.dailyTimes
import com.taskrx.mobile.AppContainer
import com.taskrx.mobile.USER
import com.taskrx.mobile.data.CreateReminderInput
import com.taskrx.mobile.data.MasterKeyStore
import com.taskrx.mobile.sync.FakeRelayTransport
import com.taskrx.mobile.sync.PillImagePayload
import com.taskrx.mobile.ui.TaskRxTheme
import com.taskrx.mobile.ui.answer.AnswerContent
import com.taskrx.mobile.ui.answer.AnswerState
import com.taskrx.mobile.ui.answer.AnswerViewModel
import com.taskrx.mobile.ui.reminders.EditReminderContent
import com.taskrx.mobile.ui.reminders.EditReminderViewModel
import com.taskrx.mobile.ui.reminders.EditState
import com.taskrx.core.events.EventStore
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import java.time.Instant
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertContentEquals
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.setMain
import org.junit.Rule
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

private val NOW = Instant.parse("2026-08-06T09:05:00Z").toEpochMilli()

@RunWith(RobolectricTestRunner::class)
class PillImageRepositoryTest {
    @get:Rule val compose = createComposeRule()

    private val tempDirs = mutableListOf<File>()

    @AfterTest
    fun tearDown() {
        tempDirs.forEach { it.deleteRecursively() }
    }

    private fun tempCacheDir(): File =
        File(ApplicationProvider.getApplicationContext<Application>().cacheDir, "pill_images_test_${System.nanoTime()}")
            .also { tempDirs += it }

    private fun samplePngBytes(): ByteArray {
        val bmp = Bitmap.createBitmap(4, 4, Bitmap.Config.ARGB_8888)
        return ByteArrayOutputStream().use { out ->
            bmp.compress(Bitmap.CompressFormat.PNG, 100, out)
            out.toByteArray()
        }
    }

    @Test
    fun `fetches authenticated image, caches under pill_images rxcui, and serves from disk when offline`() =
        runBlocking {
            val cacheDir = tempCacheDir()
            val relay = FakeRelayTransport()
            val png = samplePngBytes()
            relay.rxnormImages["6809"] = PillImagePayload(png, "image/png")
            var isOnline = true

            val repo =
                PillImageRepository(
                    cacheDir = cacheDir,
                    relay = relay,
                    tokenProvider = { "bearer-tok" },
                    online = { isOnline },
                    ioDispatcher = Dispatchers.Unconfined,
                )

            val first = repo.getImageBytes("6809")
            assertContentEquals(png, first)
            assertEquals(listOf("getRxnormImage:6809"), relay.calls)
            val cachedFile = File(cacheDir, "6809")
            assertTrue(cachedFile.isFile)
            assertContentEquals(png, cachedFile.readBytes())

            // Now go offline and make the relay fail: disk cache still serves the bytes cleanly.
            isOnline = false
            relay.failImage = IOException("offline")
            val second = repo.getImageBytes("6809")
            assertContentEquals(png, second)
            assertEquals(1, relay.calls.size, "must not re-fetch when cached on disk")
        }

    @Test
    fun `graceful null fallback when offline, unauthenticated, missing on relay, failing, or invalid rxcui`() =
        runBlocking {
            val cacheDir = tempCacheDir()
            val relay = FakeRelayTransport()
            val png = samplePngBytes()
            relay.rxnormImages["6809"] = PillImagePayload(png, "image/png")

            // Offline -> null, no network call.
            val offlineRepo =
                PillImageRepository(cacheDir, relay, tokenProvider = { "tok" }, online = { false }, ioDispatcher = Dispatchers.Unconfined)
            assertNull(offlineRepo.getImageBytes("6809"))
            assertTrue(relay.calls.isEmpty())

            // No token -> null, no network call.
            val signedOutRepo =
                PillImageRepository(cacheDir, relay, tokenProvider = { null }, online = { true }, ioDispatcher = Dispatchers.Unconfined)
            assertNull(signedOutRepo.getImageBytes("6809"))
            assertTrue(relay.calls.isEmpty())

            // Invalid / traversal rxcui -> null, no network call.
            val onlineRepo =
                PillImageRepository(cacheDir, relay, tokenProvider = { "tok" }, online = { true }, ioDispatcher = Dispatchers.Unconfined)
            assertNull(onlineRepo.getImageBytes(null))
            assertNull(onlineRepo.getImageBytes(""))
            assertNull(onlineRepo.getImageBytes("../secret"))
            assertTrue(relay.calls.isEmpty())

            // 404 (not in map) -> null cleanly.
            assertNull(onlineRepo.getImageBytes("999999"))

            // Network error -> null cleanly without throwing.
            relay.failImage = IOException("boom")
            assertNull(onlineRepo.getImageBytes("6809"))
        }

    @OptIn(ExperimentalCoroutinesApi::class)
    @Test
    fun `EditReminder and Answer screens display cached label image when rxcui is present and hide it otherwise`() {
        Dispatchers.setMain(Dispatchers.Unconfined)
        val context = ApplicationProvider.getApplicationContext<Application>()
        val cacheDir = tempCacheDir()
        val relay = FakeRelayTransport()
        val png = samplePngBytes()
        relay.rxnormImages["6809"] = PillImagePayload(png, "image/png")
        val pillImages =
            PillImageRepository(
                cacheDir = cacheDir,
                relay = relay,
                tokenProvider = { "tok-1" },
                online = { true },
                ioDispatcher = Dispatchers.Unconfined,
            )
        val keyStore = MasterKeyStore.inMemory { "test-device" }
        val eventStore = EventStore.openInMemory(keyStore.getOrCreateRecoveryKey(), keyStore.deviceId())
        val container =
            AppContainer(
                context = context,
                initialEventStore = eventStore,
                keyStore = keyStore,
                clock = { NOW },
                pillImages = pillImages,
            )
        try {
            container.notifications.currentUser.set(USER)
            runBlocking {
                container.reminders.create(
                    CreateReminderInput(
                        id = "med-with-rxcui",
                        userId = USER,
                        kind = ReminderKind.Medication,
                        name = "Metformin",
                        rxcui = "6809",
                        schedule = dailyTimes(listOf("09:00")),
                    ),
                )
                container.reminders.create(
                    CreateReminderInput(
                        id = "med-no-rxcui",
                        userId = USER,
                        kind = ReminderKind.Medication,
                        name = "Vitamin D",
                        rxcui = null,
                        schedule = dailyTimes(listOf("09:00")),
                    ),
                )
            }

            // EditReminderViewModel loads label image for medication with rxcui.
            val editVm = EditReminderViewModel(container)
            runBlocking { editVm.load("med-with-rxcui").join() }
            val editState = editVm.state.value as EditState.Editing
            assertNotNull(editState.labelImage)

            // AnswerViewModel loads label image for medication with rxcui.
            val answerVm = AnswerViewModel(container, toast = {})
            runBlocking { answerVm.load("med-with-rxcui", NOW).join() }
            val answerState = answerVm.state.value as AnswerState.Loaded
            assertNotNull(answerState.labelImage)

            // Medication without rxcui has null labelImage.
            val answerNoRxcuiVm = AnswerViewModel(container, toast = {})
            runBlocking { answerNoRxcuiVm.load("med-no-rxcui", NOW).join() }
            val answerNoRxcuiState = answerNoRxcuiVm.state.value as AnswerState.Loaded
            assertNull(answerNoRxcuiState.labelImage)

            // Render EditReminderContent with image -> displays manufacturer label image.
            compose.setContent {
                TaskRxTheme {
                    EditReminderContent(editState, editVm, now = { NOW })
                }
            }
            compose.onNodeWithTag("pill_label_image").assertExists()
            compose.onNodeWithContentDescription("Manufacturer label image for Metformin").assertExists()
            compose.onNodeWithText("Manufacturer label").assertExists()
        } finally {
            eventStore.close()
            Dispatchers.resetMain()
        }
    }

    @OptIn(ExperimentalCoroutinesApi::class)
    @Test
    fun `AnswerContent renders label image when present and omits card cleanly when absent`() {
        val png = samplePngBytes()
        val med =
            com.taskrx.core.domain.createReminder(
                id = "m1",
                userId = USER,
                kind = ReminderKind.Medication,
                name = "Metformin",
                schedule = dailyTimes(listOf("09:00")),
                createdAt = NOW,
                updatedAt = NOW,
            )
        val instance =
            com.taskrx.core.domain.createReminderInstance(
                id = "i1",
                reminderId = "m1",
                userId = USER,
                reminderKind = ReminderKind.Medication,
                scheduledTime = NOW,
                createdAt = NOW,
                updatedAt = NOW,
            )

        compose.setContent {
            TaskRxTheme {
                AnswerContent(
                    state = AnswerState.Loaded(med, NOW, instance, labelImage = LabelImage(png)),
                    now = NOW,
                    snoozeMinutes = 15,
                    onComplete = {},
                    onCompleteAt = { _, _, _ -> },
                    onSkip = {},
                    onSnooze = {},
                    onReschedule = { _, _ -> },
                    onUndo = {},
                    onDone = {},
                )
            }
        }
        compose.onNodeWithTag("pill_label_image").assertExists()
        compose.onNodeWithContentDescription("Manufacturer label image for Metformin").assertExists()
    }

    @Test
    fun `AnswerContent omits label image card when labelImage is null`() {
        val med =
            com.taskrx.core.domain.createReminder(
                id = "m1",
                userId = USER,
                kind = ReminderKind.Medication,
                name = "Vitamin D",
                schedule = dailyTimes(listOf("09:00")),
                createdAt = NOW,
                updatedAt = NOW,
            )
        val instance =
            com.taskrx.core.domain.createReminderInstance(
                id = "i1",
                reminderId = "m1",
                userId = USER,
                reminderKind = ReminderKind.Medication,
                scheduledTime = NOW,
                createdAt = NOW,
                updatedAt = NOW,
            )

        compose.setContent {
            TaskRxTheme {
                AnswerContent(
                    state = AnswerState.Loaded(med, NOW, instance, labelImage = null),
                    now = NOW,
                    snoozeMinutes = 15,
                    onComplete = {},
                    onCompleteAt = { _, _, _ -> },
                    onSkip = {},
                    onSnooze = {},
                    onReschedule = { _, _ -> },
                    onUndo = {},
                    onDone = {},
                )
            }
        }
        assertEquals(0, compose.onAllNodesWithTag("pill_label_image").fetchSemanticsNodes().size)
    }
}
