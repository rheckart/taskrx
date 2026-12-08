package com.taskrx.mobile.ui

import com.taskrx.core.domain.DEFAULT_PROFILE_ID
import com.taskrx.core.domain.SourceKind
import com.taskrx.mobile.USER
import com.taskrx.mobile.ui.settings.SettingsViewModel
import java.time.Instant
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

private val NOW = Instant.parse("2026-08-06T12:00:00Z").toEpochMilli()

@RunWith(RobolectricTestRunner::class)
class SettingsViewModelTest {
    @Test
    fun `refresh lists the watched sources`() =
        withUi(NOW) {
            container.watchSources.create(
                com.taskrx.mobile.data.CreateWatchedSourceInput(USER, SourceKind.Email, "waste@city.example", "Waste"),
            )
            val vm = SettingsViewModel(container)

            vm.refresh().join()

            assertFalse(vm.state.value.loading)
            assertEquals(listOf("Waste"), vm.state.value.sources.map { it.label })
        }

    @Test
    fun `an email is lowercased and must look like an address`() =
        withUi(NOW) {
            val vm = SettingsViewModel(container)
            vm.startAdd()
            vm.setValue("  Waste@City.Example ")

            assertEquals("waste@city.example", vm.state.value.normalizedValue)

            vm.setValue("not an address")
            assertNull(vm.state.value.normalizedValue)
            assertFalse(vm.state.value.canSave)
        }

    @Test
    fun `saving stores the canonical value and clears the form`() =
        withUi(NOW) {
            val vm = SettingsViewModel(container)
            vm.startAdd()
            vm.setValue("Waste@City.Example")
            vm.setLabel("Waste")

            vm.saveSource().join()

            assertFalse(vm.state.value.adding)
            assertEquals("", vm.state.value.value)
            val source = container.watchSources.list(USER).single()
            assertEquals("waste@city.example", source.value)
            assertEquals("Waste", source.label)
        }

    @Test
    fun `an app package keeps its spelling`() =
        withUi(NOW) {
            val vm = SettingsViewModel(container)
            vm.startAdd()
            vm.setKind(SourceKind.App)
            vm.setValue(" com.example.app ")

            assertEquals("com.example.app", vm.state.value.normalizedValue)
        }

    @Test
    fun `removing a source deletes it`() =
        withUi(NOW) {
            val created =
                container.watchSources.create(
                    com.taskrx.mobile.data.CreateWatchedSourceInput(USER, SourceKind.Email, "waste@city.example", "Waste"),
                )
            val vm = SettingsViewModel(container)
            vm.refresh().join()

            vm.remove(created).join()
            vm.refresh().join()

            assertTrue(container.watchSources.list(USER).isEmpty())
            assertTrue(vm.state.value.sources.isEmpty())
        }

    @Test
    fun `refresh offers the seen apps that are not watched yet`() =
        withUi(NOW) {
            container.seenApps.record("com.example.waste")
            container.seenApps.record("com.example.news")
            container.watchSources.create(
                com.taskrx.mobile.data.CreateWatchedSourceInput(USER, SourceKind.App, "com.example.news", "News"),
            )
            val vm = SettingsViewModel(container)

            vm.refresh().join()

            assertEquals(listOf("com.example.waste"), vm.state.value.seenApps)
        }

    @Test
    fun `approving a seen app watches it as an App source`() =
        withUi(NOW) {
            container.seenApps.record("com.example.waste")
            val vm = SettingsViewModel(container)
            vm.refresh().join()

            vm.approveSeenApp("com.example.waste").join()
            vm.refresh().join()

            val source = container.watchSources.list(USER).single()
            assertEquals(SourceKind.App, source.kind)
            assertEquals("com.example.waste", source.value)
            assertTrue(vm.state.value.seenApps.isEmpty())
        }

    @Test
    fun `importRecoveryKey validates blank input, surfaces invalid keys, and updates recoveryKey when valid`() =
        withUi(NOW) {
            val freshKey = com.taskrx.core.events.RecoveryKeys.generate()
            val vm = SettingsViewModel(container)
            vm.startImportRecoveryKey()
            assertTrue(vm.state.value.importingKey)

            vm.importRecoveryKey().join()
            assertEquals("Enter your recovery key.", vm.state.value.importKeyError)

            vm.setImportRecoveryKeyInput("bad-key")
            vm.importRecoveryKey().join()
            assertTrue(vm.state.value.importKeyError != null)
            assertTrue(vm.state.value.importingKey)

            vm.setImportRecoveryKeyInput(freshKey)
            vm.importRecoveryKey().join()
            assertFalse(vm.state.value.importingKey)
            assertEquals(freshKey, vm.state.value.recoveryKey)
            assertEquals(freshKey, container.keyStore.recoveryKey())
        }

    @Test
    fun `profiles can be created, renamed, and archived and archiving resets active profile`() =
        withUi(NOW) {
            val vm = SettingsViewModel(container)
            vm.refresh().join()
            assertEquals(listOf(DEFAULT_PROFILE_ID), vm.state.value.profiles.map { it.id })

            vm.startAddProfile()
            vm.setNewProfileName("Mom")
            vm.saveNewProfile().join()

            assertFalse(vm.state.value.addingProfile)
            assertEquals(listOf("Me", "Mom"), vm.state.value.profiles.map { it.name })
            val mom = vm.state.value.profiles.single { it.id != DEFAULT_PROFILE_ID }

            vm.selectProfile(mom.id)
            assertEquals(mom.id, container.activeProfileId.value)

            val selfProfile = vm.state.value.profiles.single { it.id == DEFAULT_PROFILE_ID }
            vm.startRenameProfile(selfProfile)
            vm.setRenameProfileName("Alex")
            vm.saveProfileRename().join()
            assertEquals("Alex", vm.state.value.profiles.single { it.id == DEFAULT_PROFILE_ID }.name)

            vm.archiveProfile(selfProfile).join()
            assertEquals(2, vm.state.value.profiles.size)

            vm.archiveProfile(mom).join()
            assertEquals(listOf(DEFAULT_PROFILE_ID), vm.state.value.profiles.map { it.id })
            assertEquals(DEFAULT_PROFILE_ID, container.activeProfileId.value)
        }
}
