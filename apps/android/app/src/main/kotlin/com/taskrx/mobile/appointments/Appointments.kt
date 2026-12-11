package com.taskrx.mobile.appointments

import android.content.Intent
import android.net.Uri
import com.taskrx.core.domain.OnceTimes
import com.taskrx.core.domain.Reminder
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.schedule.nextOccurrences

/**
 * Appointments follow ADR 0001 strictly: no third `Kind`. An appointment is a regular `Task`
 * Reminder tagged with [APPOINTMENT_TAG], carrying optional doctor/location/contact details
 * in plain, human-readable `instructions` lines without any schema change.
 */
const val APPOINTMENT_TAG = "appointment"

fun Reminder.isAppointment(): Boolean =
    kind == ReminderKind.Task && tags.any { it.equals(APPOINTMENT_TAG, ignoreCase = true) }

fun filterAppointments(reminders: List<Reminder>): List<Reminder> =
    reminders.filter { it.active && it.isAppointment() }

data class AppointmentDetails(
    val doctorName: String? = null,
    val clinic: String? = null,
    val phone: String? = null,
    val address: String? = null,
    val notes: String? = null,
)

/**
 * Formats optional appointment metadata as readable `instructions` text that works cleanly
 * across Android, Desktop Companion, and plain reminder editors without schema breakage.
 */
fun formatAppointmentInstructions(details: AppointmentDetails): String? {
    val lines =
        buildList {
            details.doctorName?.trim()?.takeIf { it.isNotEmpty() }?.let { add("Doctor: $it") }
            details.clinic?.trim()?.takeIf { it.isNotEmpty() }?.let { add("Clinic: $it") }
            details.phone?.trim()?.takeIf { it.isNotEmpty() }?.let { add("Phone: $it") }
            details.address?.trim()?.takeIf { it.isNotEmpty() }?.let { add("Location: $it") }
            details.notes?.trim()?.takeIf { it.isNotEmpty() }?.let { add("Notes: $it") }
        }
    return lines.takeIf { it.isNotEmpty() }?.joinToString("\n")
}

/**
 * Parses readable appointment `instructions` lines into [AppointmentDetails]. Any unrecognized
 * plain lines are preserved in [AppointmentDetails.notes] so hand-written notes are never lost.
 */
fun parseAppointmentInstructions(instructions: String?): AppointmentDetails {
    if (instructions.isNullOrBlank()) return AppointmentDetails()
    var doctor: String? = null
    var clinic: String? = null
    var phone: String? = null
    var address: String? = null
    val noteLines = mutableListOf<String>()

    for (rawLine in instructions.lines()) {
        val line = rawLine.trim()
        if (line.isEmpty()) continue
        val colon = line.indexOf(':')
        if (colon > 0) {
            val key = line.substring(0, colon).trim().lowercase()
            val value = line.substring(colon + 1).trim()
            if (value.isNotEmpty()) {
                when (key) {
                    "doctor" -> {
                        doctor = value
                        continue
                    }
                    "clinic" -> {
                        clinic = value
                        continue
                    }
                    "phone", "tel" -> {
                        phone = value
                        continue
                    }
                    "location", "address" -> {
                        address = value
                        continue
                    }
                    "notes", "note" -> {
                        noteLines += value
                        continue
                    }
                }
            }
        }
        noteLines += line
    }

    return AppointmentDetails(
        doctorName = doctor,
        clinic = clinic,
        phone = phone,
        address = address,
        notes = noteLines.takeIf { it.isNotEmpty() }?.joinToString("\n"),
    )
}

/**
 * Fills in missing clinic/phone/address from a matching local [DoctorContact] when the
 * appointment names that doctor. Explicit values on the appointment always win.
 */
fun resolveAppointmentContact(
    details: AppointmentDetails,
    contacts: List<DoctorContact>,
): AppointmentDetails {
    val doctorName = details.doctorName?.trim()?.takeIf { it.isNotEmpty() } ?: return details
    val match = contacts.firstOrNull { it.name.equals(doctorName, ignoreCase = true) } ?: return details
    return details.copy(
        clinic = details.clinic ?: match.clinic.takeIf { it.isNotBlank() },
        phone = details.phone ?: match.phone.takeIf { it.isNotBlank() },
        address = details.address ?: match.address.takeIf { it.isNotBlank() },
    )
}

/** Resolves the appointment's upcoming (or one-time) display instant for sorting and row copy. */
fun appointmentMoment(reminder: Reminder, now: Long): Long? =
    runCatching { nextOccurrences(reminder, now, 1).firstOrNull()?.fireAt }.getOrNull()
        ?: (reminder.schedule as? OnceTimes)?.at

/** Builds a one-tap `tel:` dialer intent (no CALL_PHONE permission needed), or null if blank. */
fun buildDialIntent(phone: String?): Intent? {
    val trimmed = phone?.trim()?.takeIf { it.isNotEmpty() } ?: return null
    return Intent(Intent.ACTION_DIAL, Uri.parse("tel:${Uri.encode(trimmed)}"))
}

/** Builds a one-tap `geo:` maps intent for an address or clinic location, or null if blank. */
fun buildMapIntent(address: String?): Intent? {
    val trimmed = address?.trim()?.takeIf { it.isNotEmpty() } ?: return null
    return Intent(Intent.ACTION_VIEW, Uri.parse("geo:0,0?q=${Uri.encode(trimmed)}"))
}
