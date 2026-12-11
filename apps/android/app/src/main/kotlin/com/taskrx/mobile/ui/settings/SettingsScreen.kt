package com.taskrx.mobile.ui.settings

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.taskrx.core.domain.DEFAULT_PROFILE_ID
import com.taskrx.core.domain.Profile
import com.taskrx.core.domain.SourceKind
import com.taskrx.core.domain.WatchedSource
import com.taskrx.core.snooze.SNOOZE_CHOICES_MINUTES
import com.taskrx.mobile.R
import com.taskrx.mobile.TaskRxApplication
import com.taskrx.mobile.settings.AppSettings
import com.taskrx.mobile.settings.ThemeMode
import com.taskrx.mobile.ui.TaskRxColors
import com.taskrx.mobile.ui.components.ChoiceRow
import com.taskrx.mobile.ui.components.ErrorText
import com.taskrx.mobile.ui.components.FieldLabel
import com.taskrx.mobile.ui.components.HintText
import com.taskrx.mobile.ui.components.PrimaryButton

/**
 * Settings screen: snooze length, Sync & Encryption recovery key management, watched senders/apps,
 * and notification access.
 */
@Composable
fun SettingsContent(
    snoozeMinutes: Int,
    onSnoozeMinutes: (Int) -> Unit,
    modifier: Modifier = Modifier,
    nagEnabled: Boolean? = null,
    onNagEnabled: ((Boolean) -> Unit)? = null,
    themeMode: ThemeMode = ThemeMode.SYSTEM,
    onThemeMode: (ThemeMode) -> Unit = {},
    watchedSources: List<WatchedSource> = emptyList(),
    watchedLoading: Boolean = false,
    watchedError: String? = null,
    adding: Boolean = false,
    onStartAdd: () -> Unit = {},
    onCancelAdd: () -> Unit = {},
    newKind: SourceKind = SourceKind.Email,
    onNewKind: (SourceKind) -> Unit = {},
    newValue: String = "",
    onNewValue: (String) -> Unit = {},
    newLabel: String = "",
    onNewLabel: (String) -> Unit = {},
    canSaveSource: Boolean = false,
    onSaveSource: () -> Unit = {},
    onRemoveSource: (WatchedSource) -> Unit = {},
    listenerAllowed: Boolean = false,
    onOpenListenerSettings: () -> Unit = {},
    seenApps: List<String> = emptyList(),
    onApproveSeenApp: (String) -> Unit = {},
    syncConfigured: Boolean = false,
    recoveryKey: String? = null,
    onRecoveryKeyCopied: () -> Unit = {},
    importingKey: Boolean = false,
    onStartImportKey: () -> Unit = {},
    onCancelImportKey: () -> Unit = {},
    importKeyInput: String = "",
    onImportKeyInput: (String) -> Unit = {},
    importKeyError: String? = null,
    importBusy: Boolean = false,
    onSubmitImportKey: () -> Unit = {},
    profiles: List<Profile> = emptyList(),
    addingProfile: Boolean = false,
    onStartAddProfile: () -> Unit = {},
    onCancelAddProfile: () -> Unit = {},
    newProfileName: String = "",
    onNewProfileName: (String) -> Unit = {},
    onSaveNewProfile: () -> Unit = {},
    renamingProfileId: String? = null,
    renameProfileName: String = "",
    onStartRenameProfile: (Profile) -> Unit = {},
    onCancelRenameProfile: () -> Unit = {},
    onRenameProfileName: (String) -> Unit = {},
    onSaveProfileRename: () -> Unit = {},
    onArchiveProfile: (Profile) -> Unit = {},
) {
    val clipboard = LocalClipboardManager.current
    val context = LocalContext.current
    val localSettings = remember(context) { if (nagEnabled == null || onNagEnabled == null) AppSettings(context) else null }
    val persistedNagEnabled = localSettings?.nagEnabled?.collectAsState()?.value ?: true
    val effectiveNagEnabled = nagEnabled ?: persistedNagEnabled
    val handleNagToggle: (Boolean) -> Unit = { enabled ->
        if (onNagEnabled != null) {
            onNagEnabled(enabled)
        } else {
            localSettings?.setNagEnabled(enabled)
            val app = context.applicationContext as? TaskRxApplication
            if (app != null) {
                app.container.settings.setNagEnabled(enabled)
                app.container.notifications.rescheduleInBackground(app.container.session.userId)
            }
        }
    }
    Column(modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(16.dp)) {
        Text(stringResource(R.string.settings_snooze_title), fontWeight = FontWeight.SemiBold)
        Text(
            stringResource(R.string.settings_snooze_hint),
            Modifier.padding(top = 4.dp, bottom = 8.dp),
            color = TaskRxColors.Secondary,
        )
        Column(Modifier.selectableGroup(), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            for (minutes in SNOOZE_CHOICES_MINUTES) {
                Row(
                    Modifier
                        .fillMaxWidth()
                        .selectable(selected = minutes == snoozeMinutes, role = Role.RadioButton, onClick = { onSnoozeMinutes(minutes) }),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    RadioButton(selected = minutes == snoozeMinutes, onClick = null)
                    Text(
                        if (minutes == 60) {
                            stringResource(R.string.settings_snooze_one_hour)
                        } else {
                            stringResource(R.string.settings_snooze_minutes, minutes)
                        },
                        Modifier.padding(start = 12.dp, top = 12.dp, bottom = 12.dp),
                    )
                }
            }
        }

        FieldLabel(stringResource(R.string.settings_nag_section), Modifier.padding(top = 32.dp))
        Row(
            Modifier
                .fillMaxWidth()
                .padding(top = 8.dp)
                .toggleable(
                    value = effectiveNagEnabled,
                    role = Role.Switch,
                    onValueChange = handleNagToggle,
                ),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(Modifier.weight(1f).padding(end = 12.dp)) {
                Text(stringResource(R.string.settings_nag_title), fontWeight = FontWeight.SemiBold)
                Text(
                    stringResource(R.string.settings_nag_hint),
                    Modifier.padding(top = 4.dp),
                    color = TaskRxColors.Secondary,
                )
            }
            Switch(checked = effectiveNagEnabled, onCheckedChange = null)
        }

        FieldLabel(stringResource(R.string.settings_theme_section), Modifier.padding(top = 32.dp))
        HintText(stringResource(R.string.settings_theme_hint))
        ChoiceRow(
            listOf(
                ThemeMode.SYSTEM to stringResource(R.string.settings_theme_system),
                ThemeMode.LIGHT to stringResource(R.string.settings_theme_light),
                ThemeMode.DARK to stringResource(R.string.settings_theme_dark),
            ),
            themeMode,
            onThemeMode,
            Modifier.padding(top = 4.dp),
        )

        FieldLabel(stringResource(R.string.settings_profiles_section), Modifier.padding(top = 32.dp))
        HintText(stringResource(R.string.settings_profiles_hint))
        for (profile in profiles) {
            if (renamingProfileId == profile.id) {
                OutlinedTextField(
                    value = renameProfileName,
                    onValueChange = onRenameProfileName,
                    modifier = Modifier.fillMaxWidth().padding(top = 8.dp),
                    singleLine = true,
                    label = { Text(stringResource(R.string.settings_profile_name_label)) },
                )
                PrimaryButton(
                    stringResource(R.string.settings_profile_save_name),
                    onSaveProfileRename,
                    Modifier.padding(top = 8.dp),
                    enabled = renameProfileName.trim().isNotEmpty(),
                )
                TextButton(onClick = onCancelRenameProfile) { Text(stringResource(R.string.settings_cancel)) }
            } else {
                val renameCd = stringResource(R.string.settings_cd_rename_profile, profile.name)
                val archiveCd = stringResource(R.string.settings_cd_archive_profile, profile.name)
                Row(Modifier.fillMaxWidth().padding(top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(profile.name, Modifier.weight(1f), fontWeight = FontWeight.SemiBold)
                    TextButton(
                        onClick = { onStartRenameProfile(profile) },
                        modifier = Modifier.semantics { contentDescription = renameCd },
                    ) { Text(stringResource(R.string.settings_profile_rename)) }
                    if (profile.id != DEFAULT_PROFILE_ID) {
                        TextButton(
                            onClick = { onArchiveProfile(profile) },
                            modifier = Modifier.semantics { contentDescription = archiveCd },
                        ) { Text(stringResource(R.string.settings_profile_archive), color = TaskRxColors.Error) }
                    }
                }
            }
        }
        if (addingProfile) {
            OutlinedTextField(
                value = newProfileName,
                onValueChange = onNewProfileName,
                modifier = Modifier.fillMaxWidth().padding(top = 8.dp),
                singleLine = true,
                placeholder = { Text(stringResource(R.string.settings_profile_name_placeholder)) },
            )
            PrimaryButton(
                stringResource(R.string.settings_profile_add),
                onSaveNewProfile,
                Modifier.padding(top = 12.dp),
                enabled = newProfileName.trim().isNotEmpty(),
            )
            TextButton(onClick = onCancelAddProfile, modifier = Modifier.padding(top = 4.dp)) { Text(stringResource(R.string.settings_cancel)) }
        } else {
            TextButton(onClick = onStartAddProfile, Modifier.padding(top = 8.dp)) { Text(stringResource(R.string.settings_profile_add_button)) }
        }

        if (syncConfigured || recoveryKey != null) {
            FieldLabel(stringResource(R.string.settings_sync_section), Modifier.padding(top = 32.dp))
            HintText(stringResource(R.string.settings_sync_hint))
            if (recoveryKey != null) {
                Text(
                    recoveryKey,
                    Modifier.padding(top = 8.dp),
                    fontFamily = FontFamily.Monospace,
                    fontWeight = FontWeight.SemiBold,
                )
                TextButton(
                    onClick = {
                        clipboard.setText(AnnotatedString(recoveryKey))
                        onRecoveryKeyCopied()
                    },
                ) {
                    Text(stringResource(R.string.settings_copy_recovery_key))
                }
            }
            if (importingKey) {
                OutlinedTextField(
                    value = importKeyInput,
                    onValueChange = onImportKeyInput,
                    modifier = Modifier.fillMaxWidth().padding(top = 8.dp),
                    enabled = !importBusy,
                    singleLine = true,
                    label = { Text(stringResource(R.string.settings_recovery_key_label)) },
                    placeholder = { Text(stringResource(R.string.settings_recovery_key_placeholder)) },
                )
                importKeyError?.let { ErrorText(it) }
                PrimaryButton(
                    stringResource(R.string.settings_import_resync),
                    onSubmitImportKey,
                    Modifier.padding(top = 12.dp),
                    enabled = importKeyInput.trim().isNotEmpty(),
                    busy = importBusy,
                )
                TextButton(onClick = onCancelImportKey, enabled = !importBusy) { Text(stringResource(R.string.settings_cancel)) }
            } else {
                TextButton(onClick = onStartImportKey) { Text(stringResource(R.string.settings_import_recovery_key)) }
            }
        }

        FieldLabel(stringResource(R.string.settings_watched_section), Modifier.padding(top = 32.dp))
        HintText(stringResource(R.string.settings_watched_hint))
        watchedError?.let { ErrorText(stringResource(R.string.settings_watched_error, it)) }
        if (watchedLoading) {
            Text(stringResource(R.string.settings_watched_loading), Modifier.padding(top = 8.dp), color = TaskRxColors.Secondary)
        }
        for (source in watchedSources) {
            Row(Modifier.fillMaxWidth().padding(top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text(source.label, fontWeight = FontWeight.SemiBold)
                    Text(
                        if (source.kind == SourceKind.Email) source.value else stringResource(R.string.settings_watched_app_value, source.value),
                        color = TaskRxColors.Secondary,
                    )
                }
                TextButton(onClick = { onRemoveSource(source) }) { Text(stringResource(R.string.settings_remove), color = TaskRxColors.Error) }
            }
        }
        if (adding) {
            FieldLabel(stringResource(R.string.settings_what_to_watch))
            ChoiceRow(
                listOf(
                    SourceKind.Email to stringResource(R.string.settings_source_kind_email),
                    SourceKind.App to stringResource(R.string.settings_source_kind_app),
                ),
                newKind,
                onNewKind,
            )
            OutlinedTextField(
                value = newValue,
                onValueChange = onNewValue,
                modifier = Modifier.fillMaxWidth().padding(top = 8.dp),
                singleLine = true,
                placeholder = {
                    Text(
                        stringResource(
                            if (newKind == SourceKind.Email) R.string.settings_source_email_placeholder else R.string.settings_source_app_placeholder,
                        ),
                    )
                },
            )
            OutlinedTextField(
                value = newLabel,
                onValueChange = onNewLabel,
                modifier = Modifier.fillMaxWidth().padding(top = 8.dp),
                singleLine = true,
                placeholder = { Text(stringResource(R.string.settings_source_label_placeholder)) },
            )
            PrimaryButton(stringResource(R.string.settings_watch_it), onSaveSource, Modifier.padding(top = 16.dp), enabled = canSaveSource)
            TextButton(onClick = onCancelAdd, modifier = Modifier.padding(top = 8.dp)) { Text(stringResource(R.string.settings_cancel)) }
        } else {
            TextButton(onClick = onStartAdd, Modifier.padding(top = 8.dp)) { Text(stringResource(R.string.settings_add_source_button)) }
        }

        FieldLabel(stringResource(R.string.settings_notifications_section), Modifier.padding(top = 32.dp))
        HintText(stringResource(R.string.settings_notifications_hint))
        Row(Modifier.fillMaxWidth().padding(top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text(
                    stringResource(if (listenerAllowed) R.string.settings_listener_on else R.string.settings_listener_off),
                    fontWeight = FontWeight.SemiBold,
                )
                Text(
                    stringResource(if (listenerAllowed) R.string.settings_listener_on_hint else R.string.settings_listener_off_hint),
                    color = TaskRxColors.Secondary,
                )
            }
            TextButton(onClick = onOpenListenerSettings) {
                Text(stringResource(if (listenerAllowed) R.string.settings_listener_change else R.string.settings_listener_turn_on))
            }
        }
        if (seenApps.isNotEmpty()) {
            FieldLabel(stringResource(R.string.settings_seen_apps_section), Modifier.padding(top = 16.dp))
            HintText(stringResource(R.string.settings_seen_apps_hint))
            for (app in seenApps) {
                Row(Modifier.fillMaxWidth().padding(top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(app, Modifier.weight(1f))
                    TextButton(onClick = { onApproveSeenApp(app) }) { Text(stringResource(R.string.settings_seen_apps_watch)) }
                }
            }
        }
    }
}

/** "5 minutes", "1 hour": a snooze length as the list shows it. */
fun snoozeLabel(minutes: Int): String = if (minutes == 60) "1 hour" else "$minutes minutes"
