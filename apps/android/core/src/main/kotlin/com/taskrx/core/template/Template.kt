package com.taskrx.core.template

import com.taskrx.core.domain.Priority
import com.taskrx.core.domain.Reminder
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.ScheduleTimes
import com.taskrx.core.domain.Timestamped
import com.taskrx.core.domain.TimezonePolicy
import com.taskrx.core.internal.ffiCall
import com.taskrx.core.internal.toDomain
import com.taskrx.core.internal.toFfi
import com.taskrx.core.parser.ReminderDraft
import uniffi.taskrx_core.templateFromReminder as ffiTemplateFromReminder
import uniffi.taskrx_core.templateToDraft as ffiTemplateToDraft
import uniffi.taskrx_core.templateToReminderDraft as ffiTemplateToReminderDraft
import uniffi.taskrx_core.validateTemplate as ffiValidateTemplate

/** A saved, reusable preset for creating a Medication or Task [Reminder]. */
data class Template(
    val id: String,
    val userId: String,
    val name: String,
    val kind: ReminderKind,
    val dosage: String?,
    val instructions: String?,
    val schedule: ScheduleTimes,
    val timezonePolicy: TimezonePolicy,
    val tags: List<String>,
    val pillsPerDose: Double?,
    val refillReminderDays: Int?,
    val rxcui: String?,
    val createdAt: Long,
    override val updatedAt: Long,
) : Timestamped

/** Form draft fields prefilled from a [Template], preserving [timezonePolicy] and [tags]. */
data class TemplateDraft(
    val name: String,
    val kind: ReminderKind,
    val priority: Priority,
    val dosage: String?,
    val instructions: String?,
    val schedule: ScheduleTimes,
    val timezonePolicy: TimezonePolicy,
    val tags: List<String>,
    val pillsPerDose: Double?,
    val refillReminderDays: Int?,
    val rxcui: String?,
)

/** Validates a [Template], throwing [IllegalArgumentException] when invalid. */
fun validateTemplate(template: Template) = ffiCall { ffiValidateTemplate(template.toFfi()) }

/** Builds a [Template] from an existing [Reminder], stripping medication-only fields on tasks. */
fun templateFromReminder(
    reminder: Reminder,
    id: String,
    nowMs: Long,
    rxcui: String? = null,
): Template = ffiTemplateFromReminder(reminder.toFfi(), id, rxcui, nowMs).toDomain()

/** Builds full form draft fields ([TemplateDraft]) from a [Template]. */
fun templateToDraft(template: Template): TemplateDraft =
    ffiTemplateToDraft(template.toFfi()).toDomain()

/** Builds a parser-compatible [ReminderDraft] from a [Template]. */
fun templateToReminderDraft(template: Template): ReminderDraft =
    ffiTemplateToReminderDraft(template.toFfi()).toDomain()
