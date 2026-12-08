package com.taskrx.mobile.data

import com.taskrx.core.domain.DEFAULT_PROFILE_ID
import com.taskrx.core.domain.OnceTimes
import com.taskrx.core.domain.PlanStep
import com.taskrx.core.domain.PlanStepAction
import com.taskrx.core.domain.PlanStepOffset
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.TimezonePolicy
import com.taskrx.core.domain.dailyTimes
import com.taskrx.core.domain.onceTimes
import com.taskrx.core.plan.planProposals
import com.taskrx.mobile.HOUR
import com.taskrx.mobile.USER
import com.taskrx.mobile.withFixture
import java.time.Instant
import java.time.ZoneOffset
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.test.assertTrue
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

private val NOW = Instant.parse("2026-08-01T08:00:00Z").toEpochMilli()
private val ANCHOR = Instant.parse("2026-08-10T09:00:00Z").toEpochMilli()

@RunWith(RobolectricTestRunner::class)
class SpacingAndPlansRepositoryTest {
    @Test
    fun `RemindersRepository persists TimezonePolicy on create and update`() =
        withFixture(NOW) {
            val created =
                container.reminders.create(
                    CreateReminderInput(
                        id = "tz-med",
                        userId = USER,
                        kind = ReminderKind.Medication,
                        name = "Thyroid",
                        schedule = dailyTimes(listOf("08:00")),
                        timezonePolicy = TimezonePolicy.FixedZone("America/New_York"),
                    ),
                )
            assertEquals(TimezonePolicy.FixedZone("America/New_York"), created.timezonePolicy)

            val switchedBack =
                container.reminders.update(
                    created.id,
                    UpdateReminderPatch(timezonePolicy = TimezonePolicy.FollowLocalClock),
                )
            assertEquals(TimezonePolicy.FollowLocalClock, switchedBack.timezonePolicy)

            val switchedFixed =
                container.reminders.update(
                    created.id,
                    UpdateReminderPatch(timezonePolicy = TimezonePolicy.FixedZone("Europe/London")),
                )
            assertEquals(TimezonePolicy.FixedZone("Europe/London"), switchedFixed.timezonePolicy)
        }

    @Test
    fun `SpacingRulesRepository CRUD is profile-scoped`() =
        withFixture(NOW) {
            container.profiles.create(USER, "Mom", id = "mom")
            val rSelf = container.spacingRules.upsert(USER, DEFAULT_PROFILE_ID, "a", "b", 240, label = "4h")
            val rMom = container.spacingRules.upsert(USER, "mom", "c", "d", 120, label = "2h")

            assertEquals(listOf(rSelf.id), container.spacingRules.active(USER, DEFAULT_PROFILE_ID).map { it.id })
            assertEquals(listOf(rMom.id), container.spacingRules.active(USER, "mom").map { it.id })
            assertEquals(2, container.spacingRules.active(USER).size)

            val updated = container.spacingRules.upsert(USER, DEFAULT_PROFILE_ID, "a", "b", 180, label = "3h", id = rSelf.id)
            assertEquals(180, updated.minGapMinutes)
            assertEquals("3h", updated.label)

            container.spacingRules.delete(rSelf.id)
            assertNull(container.spacingRules.get(rSelf.id))
            assertTrue(container.spacingRules.active(USER, DEFAULT_PROFILE_ID).isEmpty())
        }

    @Test
    fun `PlansRepository upsert and shiftAnchor never mutate Reminders until proposals are applied`() =
        withFixture(NOW) {
            val med =
                container.reminders.create(
                    CreateReminderInput(
                        id = "prep-med",
                        userId = USER,
                        kind = ReminderKind.Medication,
                        name = "Prep",
                        schedule = onceTimes(NOW + 2 * HOUR),
                    ),
                )
            val plan =
                container.plans.upsert(
                    userId = USER,
                    profileId = DEFAULT_PROFILE_ID,
                    name = "Prep Plan",
                    anchorAt = ANCHOR,
                    anchorDate = "2026-08-10",
                    steps =
                        listOf(
                            PlanStep(
                                id = "s1",
                                reminderId = med.id,
                                offset = PlanStepOffset.MinutesFromAnchor(-120L),
                                action = PlanStepAction.UpdateSchedule,
                                label = "2h before",
                            ),
                        ),
                )
            assertEquals(onceTimes(NOW + 2 * HOUR), container.reminders.get(med.id)?.schedule)

            val shifted = container.plans.shiftAnchor(plan.id, ANCHOR + 24 * HOUR, "2026-08-11")
            assertEquals(ANCHOR + 24 * HOUR, shifted.anchorAt)
            assertEquals(onceTimes(NOW + 2 * HOUR), container.reminders.get(med.id)?.schedule)

            val proposals = planProposals(shifted, listOf(container.reminders.get(med.id)!!), emptyList(), NOW, ZoneOffset.UTC)
            assertEquals(1, proposals.size)
            assertTrue(proposals.single().applies)

            val events = container.plans.applyProposals(proposals)
            assertEquals(1, events.size)
            assertEquals(OnceTimes(ANCHOR + 24 * HOUR - 2 * HOUR), container.reminders.get(med.id)?.schedule)

            container.plans.delete(plan.id)
            assertNull(container.plans.get(plan.id))
        }
}
