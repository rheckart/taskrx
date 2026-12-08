package com.taskrx.mobile.data

import com.taskrx.core.domain.DEFAULT_PROFILE_ID
import com.taskrx.core.domain.DEFAULT_PROFILE_NAME
import com.taskrx.mobile.USER
import com.taskrx.mobile.withFixture
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertNotNull
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

private const val NOW = 1_700_000_000_000L

@RunWith(RobolectricTestRunner::class)
class ProfilesRepositoryTest {
    @Test
    fun `lists default Me profile, creates, renames, and archives non-default profiles`() =
        withFixture(NOW) {
            val initial = container.profiles.active(USER)
            assertEquals(1, initial.size)
            assertEquals(DEFAULT_PROFILE_ID, initial.single().id)
            assertEquals(DEFAULT_PROFILE_NAME, initial.single().name)

            val mom = container.profiles.create(USER, "  Mom  ", id = "mom")
            assertEquals("mom", mom.id)
            assertEquals("Mom", mom.name)
            assertEquals(listOf(DEFAULT_PROFILE_ID, "mom"), container.profiles.active(USER).map { it.id })

            val renamedMe = container.profiles.rename(USER, DEFAULT_PROFILE_ID, "Alex")
            assertEquals("Alex", renamedMe.name)
            assertEquals("Alex", container.profiles.get(USER, DEFAULT_PROFILE_ID)?.name)

            container.profiles.archive("mom")
            assertEquals(listOf(DEFAULT_PROFILE_ID), container.profiles.active(USER).map { it.id })
            assertEquals(2, container.profiles.list(USER, includeArchived = true).size)

            assertFailsWith<IllegalArgumentException> {
                container.profiles.archive(DEFAULT_PROFILE_ID)
            }
            assertFailsWith<IllegalArgumentException> {
                container.profiles.create(USER, "   ")
            }
            assertFailsWith<IllegalArgumentException> {
                container.profiles.create(USER, "DupSelf", id = DEFAULT_PROFILE_ID)
            }
            assertNotNull(container.profiles.get(USER, "mom"))
        }

    @Test
    fun `activeProfiles resets activeProfileId to self if currently active profile is archived`() =
        withFixture(NOW) {
            container.profiles.create(USER, "Mom", id = "mom")
            container.settings.setActiveProfileId("mom")
            assertEquals("mom", container.activeProfileId.value)

            container.profiles.archive("mom")
            val active = container.activeProfiles(USER)

            assertEquals(listOf(DEFAULT_PROFILE_ID), active.map { it.id })
            assertEquals(DEFAULT_PROFILE_ID, container.activeProfileId.value)
        }
}
