package com.taskrx.mobile.data

import com.taskrx.core.domain.Reminder
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.ScheduleTimes
import com.taskrx.core.domain.TimezonePolicy
import com.taskrx.core.events.EventStore
import com.taskrx.core.template.Template
import com.taskrx.core.template.templateFromReminder
import com.taskrx.core.template.validateTemplate

/**
 * Local repository for reusable Reminder Templates backed by the E2EE [EventStore] log.
 *
 * Every write validates the template through `:core` (`validateTemplate`), appends a
 * `TemplateUpserted` or `TemplateDeleted` event, and notifies the sync coordinator via [onWrite].
 */
class TemplatesRepository(
    private val eventStoreProvider: () -> EventStore,
    private val clock: Clock = SystemClock,
    private val newId: IdGenerator = RandomUuid,
    private val onWrite: () -> Unit = {},
) {
    constructor(
        eventStore: EventStore,
        clock: Clock = SystemClock,
        newId: IdGenerator = RandomUuid,
        onWrite: () -> Unit = {},
    ) : this({ eventStore }, clock, newId, onWrite)

    private val store: EventStore get() = eventStoreProvider()

    suspend fun list(userId: String, kind: ReminderKind? = null): List<Template> =
        store.listTemplates(userId, kind)

    suspend fun get(id: String): Template? = store.getTemplate(id)

    suspend fun upsert(template: Template): Template {
        validateTemplate(template)
        val now = clock()
        store.upsertTemplate(template, now)
        onWrite()
        return store.getTemplate(template.id) ?: template
    }

    /**
     * Saves an existing [Reminder] as a reusable [Template] using `:core`'s [templateFromReminder],
     * automatically carrying its RxCUI when the reminder is a Medication.
     */
    suspend fun saveFromReminder(
        reminder: Reminder,
        rxcui: String? = null,
        id: String? = null,
    ): Template {
        val now = clock()
        val templateId = id?.trim()?.ifEmpty { null } ?: newId()
        val resolvedRxcui =
            if (reminder.kind == ReminderKind.Medication) {
                rxcui?.trim()?.ifEmpty { null } ?: store.getReminderRxcui(reminder.id)
            } else {
                null
            }
        val template = templateFromReminder(reminder, templateId, now, resolvedRxcui)
        return upsert(template)
    }

    suspend fun create(
        userId: String,
        name: String,
        kind: ReminderKind,
        schedule: ScheduleTimes,
        dosage: String? = null,
        instructions: String? = null,
        timezonePolicy: TimezonePolicy = TimezonePolicy.FollowLocalClock,
        tags: List<String> = emptyList(),
        pillsPerDose: Double? = null,
        refillReminderDays: Int? = null,
        rxcui: String? = null,
        id: String? = null,
    ): Template {
        val now = clock()
        val templateId = id?.trim()?.ifEmpty { null } ?: newId()
        val existing = store.getTemplate(templateId)
        val isMed = kind == ReminderKind.Medication
        val template =
            Template(
                id = templateId,
                userId = userId,
                name = name.trim(),
                kind = kind,
                dosage = if (isMed) dosage?.trim()?.ifEmpty { null } else null,
                instructions = instructions?.trim()?.ifEmpty { null },
                schedule = schedule,
                timezonePolicy = timezonePolicy,
                tags = tags,
                pillsPerDose = if (isMed) pillsPerDose else null,
                refillReminderDays = if (isMed) refillReminderDays else null,
                rxcui = if (isMed) rxcui?.trim()?.ifEmpty { null } else null,
                createdAt = existing?.createdAt ?: now,
                updatedAt = now,
            )
        return upsert(template)
    }

    suspend fun delete(templateId: String) {
        val now = clock()
        store.deleteTemplate(templateId, now, now)
        onWrite()
    }
}
