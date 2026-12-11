package com.taskrx.mobile.appointments

import android.content.Context
import java.util.UUID
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.serialization.Serializable
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json

/**
 * A local-only doctor or clinic contact kept on this device.
 *
 * Deliberately NOT synced (gap analysis #8): a phone number or office address is a
 * convenience for one-tap dial/map intents, not part of the encrypted medication/task log.
 */
@Serializable
data class DoctorContact(
    val id: String,
    val name: String,
    val clinic: String = "",
    val phone: String = "",
    val address: String = "",
)

/**
 * Lightweight local-only store for [DoctorContact] records backed by private SharedPreferences.
 */
class DoctorContactsStore(
    context: Context,
    private val newId: () -> String = { UUID.randomUUID().toString() },
) {
    private val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
    private val mutable = MutableStateFlow(readPersisted())

    val contacts: StateFlow<List<DoctorContact>> = mutable

    fun list(): List<DoctorContact> {
        val fresh = readPersisted()
        mutable.value = fresh
        return fresh
    }

    fun create(
        name: String,
        clinic: String = "",
        phone: String = "",
        address: String = "",
    ): DoctorContact =
        upsert(
            DoctorContact(
                id = newId(),
                name = name,
                clinic = clinic,
                phone = phone,
                address = address,
            ),
        )

    fun upsert(contact: DoctorContact): DoctorContact {
        val trimmedName = contact.name.trim()
        require(trimmedName.isNotEmpty()) { "Doctor name must not be blank" }
        val normalized =
            DoctorContact(
                id = contact.id.trim().ifEmpty { newId() },
                name = trimmedName,
                clinic = contact.clinic.trim(),
                phone = contact.phone.trim(),
                address = contact.address.trim(),
            )
        val current = readPersisted().filterNot { it.id == normalized.id }
        val updated = (current + normalized).sortedBy { it.name.lowercase() }
        persist(updated)
        return normalized
    }

    fun delete(id: String) {
        val updated = readPersisted().filterNot { it.id == id }
        persist(updated)
    }

    private fun readPersisted(): List<DoctorContact> {
        val raw = prefs.getString(KEY_CONTACTS, null) ?: return emptyList()
        return runCatching { JSON.decodeFromString<List<DoctorContact>>(raw) }
            .getOrDefault(emptyList())
            .sortedBy { it.name.lowercase() }
    }

    private fun persist(list: List<DoctorContact>) {
        prefs.edit().putString(KEY_CONTACTS, JSON.encodeToString(list)).commit()
        mutable.value = list
    }

    private companion object {
        const val PREFS_NAME = "taskrx.doctor_contacts"
        const val KEY_CONTACTS = "contacts"
        val JSON = Json { ignoreUnknownKeys = true }
    }
}
