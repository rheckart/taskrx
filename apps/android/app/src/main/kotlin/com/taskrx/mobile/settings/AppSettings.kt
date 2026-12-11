package com.taskrx.mobile.settings

import android.content.Context
import com.taskrx.core.domain.normalizeProfileId
import com.taskrx.core.snooze.SNOOZE_CHOICES_MINUTES
import com.taskrx.core.snooze.snoozeMinutesOrDefault
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

/** Three-way device-local appearance override. Never synced. */
enum class ThemeMode(val wire: String) {
    SYSTEM("system"),
    LIGHT("light"),
    DARK("dark"),
    ;

    companion object {
        fun fromWire(value: String?): ThemeMode = entries.firstOrNull { it.wire == value } ?: SYSTEM
    }
}

/**
 * What the person has chosen in Settings, kept on this phone only.
 *
 * Not synced: a choice about how this phone behaves is not data about a reminder, and
 * syncing one number would mean a server schema change. What counts as a valid choice,
 * and what an unset or unrecognised value reads as, is :core's `snoozeMinutesOrDefault`.
 */
class AppSettings(context: Context) {
    private val prefs = context.getSharedPreferences("taskrx.settings", Context.MODE_PRIVATE)

    private val snooze =
        MutableStateFlow(snoozeMinutesOrDefault(if (prefs.contains(SNOOZE_KEY)) prefs.getInt(SNOOZE_KEY, 0) else null))

    /** How long a snooze lasts, in minutes. Every snooze button reads this at the moment it is pressed. */
    val snoozeMinutes: StateFlow<Int> = snooze

    private val activeProfile =
        MutableStateFlow(normalizeProfileId(prefs.getString(ACTIVE_PROFILE_KEY, null)))

    /** Currently selected profile in the Android UI; device-local, never synced. */
    val activeProfileId: StateFlow<String> = activeProfile

    private val theme =
        MutableStateFlow(ThemeMode.fromWire(prefs.getString(THEME_MODE_KEY, null)))

    /** Appearance override for this device (`SYSTEM`, `LIGHT`, or `DARK`). */
    val themeMode: StateFlow<ThemeMode> = theme

    private val nag = MutableStateFlow(prefs.getBoolean(NAG_ENABLED_KEY, DEFAULT_NAG_ENABLED))

    /** Whether unanswered medication reminders repeat at +5, +15, and +30 minutes. */
    val nagEnabled: StateFlow<Boolean> = nag

    /** Reads the persisted nag preference fresh so separate [AppSettings] instances stay in sync. */
    fun isNagEnabled(): Boolean = prefs.getBoolean(NAG_ENABLED_KEY, DEFAULT_NAG_ENABLED)

    fun setSnoozeMinutes(minutes: Int) {
        require(minutes in SNOOZE_CHOICES_MINUTES) { "$minutes is not an offered snooze length" }
        // commit(), not apply(): the next process start reads this file, and a snooze pressed
        // from the shade right after must not see the old value.
        prefs.edit().putInt(SNOOZE_KEY, minutes).commit()
        snooze.value = minutes
    }

    fun setActiveProfileId(profileId: String) {
        val normalized = normalizeProfileId(profileId)
        prefs.edit().putString(ACTIVE_PROFILE_KEY, normalized).commit()
        activeProfile.value = normalized
    }

    fun setThemeMode(mode: ThemeMode) {
        prefs.edit().putString(THEME_MODE_KEY, mode.wire).commit()
        theme.value = mode
    }

    fun setNagEnabled(enabled: Boolean) {
        prefs.edit().putBoolean(NAG_ENABLED_KEY, enabled).commit()
        nag.value = enabled
    }

    private companion object {
        const val SNOOZE_KEY = "snooze_minutes"
        const val ACTIVE_PROFILE_KEY = "active_profile_id"
        const val THEME_MODE_KEY = "theme_mode"
        const val NAG_ENABLED_KEY = "nag_enabled"
        const val DEFAULT_NAG_ENABLED = true
    }
}
