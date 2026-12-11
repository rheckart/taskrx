package com.taskrx.mobile.ui

import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import com.taskrx.core.domain.DEFAULT_PROFILE_ID
import com.taskrx.core.domain.Profile
import com.taskrx.mobile.settings.ThemeMode
import com.taskrx.mobile.ui.settings.SettingsContent
import com.taskrx.mobile.ui.settings.snoozeLabel
import kotlin.test.Test
import kotlin.test.assertEquals
import org.junit.Rule
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

@RunWith(RobolectricTestRunner::class)
class SettingsScreenTest {
    @get:Rule val compose = createComposeRule()

    private fun settings(chosen: Int, picked: MutableList<Int> = mutableListOf()): MutableList<Int> {
        compose.setContent { TaskRxTheme { SettingsContent(chosen, onSnoozeMinutes = { picked += it }) } }
        return picked
    }

    @Test
    fun `lists every snooze length and marks the chosen one`() {
        settings(chosen = 30)

        for (label in listOf("5 minutes", "10 minutes", "15 minutes", "30 minutes", "1 hour")) compose.onNodeWithText(label).assertExists()
        compose.onNodeWithText("30 minutes").assertIsSelected()
    }

    @Test
    fun `tapping a length chooses it`() {
        val picked = settings(chosen = 15)

        compose.onNodeWithText("1 hour").performClick()
        compose.onNodeWithText("5 minutes").performClick()

        assertEquals(listOf(60, 5), picked)
    }

    @Test
    fun `an hour is called an hour and the rest are minutes`() {
        assertEquals("1 hour", snoozeLabel(60))
        assertEquals("5 minutes", snoozeLabel(5))
    }

    @Test
    fun `the listener section says whether access is on and offers to change it`() {
        var opened = 0
        compose.setContent {
            TaskRxTheme { SettingsContent(10, onSnoozeMinutes = {}, listenerAllowed = false, onOpenListenerSettings = { opened++ }) }
        }

        compose.onNodeWithText("TaskRx cannot read app notifications yet.").assertExists()
        compose.onNodeWithText("Turn on").performScrollTo().performClick()

        assertEquals(1, opened)
    }

    @Test
    fun `seen apps are offered for approval`() {
        val approved = mutableListOf<String>()
        compose.setContent {
            TaskRxTheme {
                SettingsContent(
                    10,
                    onSnoozeMinutes = {},
                    seenApps = listOf("com.example.waste"),
                    onApproveSeenApp = { approved += it },
                )
            }
        }

        compose.onNodeWithText("com.example.waste").assertExists()
        compose.onNodeWithText("Watch").performScrollTo().performClick()

        assertEquals(listOf("com.example.waste"), approved)
    }

    @Test
    fun `Sync and Encryption section shows recovery key, copies it, and opens import flow`() {
        var copied = 0
        var startedImport = 0
        compose.setContent {
            TaskRxTheme {
                SettingsContent(
                    10,
                    onSnoozeMinutes = {},
                    syncConfigured = true,
                    recoveryKey = "TRXK-1111-2222-3333",
                    onRecoveryKeyCopied = { copied++ },
                    onStartImportKey = { startedImport++ },
                )
            }
        }

        compose.onNodeWithText("Sync & Encryption").performScrollTo().assertExists()
        compose.onNodeWithText("TRXK-1111-2222-3333").performScrollTo().assertExists()
        compose.onNodeWithText("Copy recovery key").performScrollTo().performClick()
        compose.onNodeWithText("Import recovery key").performScrollTo().performClick()

        assertEquals(1, copied)
        assertEquals(1, startedImport)
    }

    @Test
    fun `Profiles section lists profiles, starts add and rename, and omits Archive on self`() {
        val selfProfile = Profile(DEFAULT_PROFILE_ID, "u", "Me", true, 0L, 0L)
        val momProfile = Profile("mom", "u", "Mom", true, 0L, 0L)
        var startedAdd = 0
        var renamedTarget: Profile? = null
        var archivedTarget: Profile? = null

        compose.setContent {
            TaskRxTheme {
                SettingsContent(
                    10,
                    onSnoozeMinutes = {},
                    profiles = listOf(selfProfile, momProfile),
                    onStartAddProfile = { startedAdd++ },
                    onStartRenameProfile = { renamedTarget = it },
                    onArchiveProfile = { archivedTarget = it },
                )
            }
        }

        compose.onNodeWithText("Profiles").performScrollTo().assertExists()
        compose.onNodeWithText("Me").performScrollTo().assertExists()
        compose.onNodeWithText("Mom").performScrollTo().assertExists()
        compose.onNodeWithContentDescription("Archive Me").assertDoesNotExist()
        compose.onNodeWithContentDescription("Archive Mom").performScrollTo().performClick()
        compose.onNodeWithContentDescription("Rename Me").performScrollTo().performClick()
        compose.onNodeWithText("+ Add profile").performScrollTo().performClick()

        assertEquals(momProfile, archivedTarget)
        assertEquals(selfProfile, renamedTarget)
        assertEquals(1, startedAdd)
    }

    @Test
    fun `Theme section offers System, Light, and Dark and applies palette override`() {
        val picked = mutableListOf<ThemeMode>()
        compose.setContent {
            TaskRxTheme(ThemeMode.DARK) {
                SettingsContent(
                    15,
                    onSnoozeMinutes = {},
                    themeMode = ThemeMode.DARK,
                    onThemeMode = { picked += it },
                )
            }
        }

        compose.onNodeWithText("Theme").performScrollTo().assertExists()
        compose.onNodeWithText("Dark").performScrollTo().assertIsSelected()
        compose.onNodeWithText("Light").performScrollTo().performClick()
        compose.onNodeWithText("System").performScrollTo().performClick()

        assertEquals(listOf(ThemeMode.LIGHT, ThemeMode.SYSTEM), picked)
        assertEquals(false, resolveDarkTheme(ThemeMode.LIGHT, systemInDarkTheme = true))
        assertEquals(true, resolveDarkTheme(ThemeMode.DARK, systemInDarkTheme = false))
        assertEquals(true, resolveDarkTheme(ThemeMode.SYSTEM, systemInDarkTheme = true))
        assertEquals(false, resolveDarkTheme(ThemeMode.SYSTEM, systemInDarkTheme = false))
    }

    @Test
    fun `TaskRxTheme resolves LightPalette and DarkPalette according to ThemeMode`() {
        var darkPaletteObserved: TaskRxPalette? = null
        var lightPaletteObserved: TaskRxPalette? = null
        compose.setContent {
            TaskRxTheme(ThemeMode.DARK) {
                darkPaletteObserved = LocalTaskRxPalette.current
            }
            TaskRxTheme(ThemeMode.LIGHT) {
                lightPaletteObserved = LocalTaskRxPalette.current
            }
        }
        compose.waitForIdle()
        assertEquals(DarkPalette, darkPaletteObserved)
        assertEquals(LightPalette, lightPaletteObserved)
    }
}
