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
        Text("Snooze length", fontWeight = FontWeight.SemiBold)
        Text(
            "How long Snooze puts a reminder off. A snooze you already set keeps its time.",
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
                    Text(snoozeLabel(minutes), Modifier.padding(start = 12.dp, top = 12.dp, bottom = 12.dp))
                }
            }
        }

        FieldLabel("Medication reminders", Modifier.padding(top = 32.dp))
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
                Text("Repeat unanswered medication reminders", fontWeight = FontWeight.SemiBold)
                Text(
                    "Follow up at +5, +15, and +30 min while unanswered. Tasks never repeat.",
                    Modifier.padding(top = 4.dp),
                    color = TaskRxColors.Secondary,
                )
            }
            Switch(checked = effectiveNagEnabled, onCheckedChange = null)
        }

        FieldLabel("Theme", Modifier.padding(top = 32.dp))
        HintText("Choose how TaskRx looks on this device.")
        ChoiceRow(
            listOf(ThemeMode.SYSTEM to "System", ThemeMode.LIGHT to "Light", ThemeMode.DARK to "Dark"),
            themeMode,
            onThemeMode,
            Modifier.padding(top = 4.dp),
        )

        FieldLabel("Profiles", Modifier.padding(top = 32.dp))
        HintText("Keep medications and tasks separate for people you care for.")
        for (profile in profiles) {
            if (renamingProfileId == profile.id) {
                OutlinedTextField(
                    value = renameProfileName,
                    onValueChange = onRenameProfileName,
                    modifier = Modifier.fillMaxWidth().padding(top = 8.dp),
                    singleLine = true,
                    label = { Text("Profile name") },
                )
                PrimaryButton(
                    "Save name",
                    onSaveProfileRename,
                    Modifier.padding(top = 8.dp),
                    enabled = renameProfileName.trim().isNotEmpty(),
                )
                TextButton(onClick = onCancelRenameProfile) { Text("Cancel") }
            } else {
                Row(Modifier.fillMaxWidth().padding(top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(profile.name, Modifier.weight(1f), fontWeight = FontWeight.SemiBold)
                    TextButton(
                        onClick = { onStartRenameProfile(profile) },
                        modifier = Modifier.semantics { contentDescription = "Rename ${profile.name}" },
                    ) { Text("Rename") }
                    if (profile.id != DEFAULT_PROFILE_ID) {
                        TextButton(
                            onClick = { onArchiveProfile(profile) },
                            modifier = Modifier.semantics { contentDescription = "Archive ${profile.name}" },
                        ) { Text("Archive", color = TaskRxColors.Error) }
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
                placeholder = { Text("e.g. Mom") },
            )
            PrimaryButton(
                "Add profile",
                onSaveNewProfile,
                Modifier.padding(top = 12.dp),
                enabled = newProfileName.trim().isNotEmpty(),
            )
            TextButton(onClick = onCancelAddProfile, modifier = Modifier.padding(top = 4.dp)) { Text("Cancel") }
        } else {
            TextButton(onClick = onStartAddProfile, Modifier.padding(top = 8.dp)) { Text("+ Add profile") }
        }

        if (syncConfigured || recoveryKey != null) {
            FieldLabel("Sync & Encryption", Modifier.padding(top = 32.dp))
            HintText(
                "Your reminders, doses, and notices are encrypted with this recovery key before syncing. " +
                    "Keep it somewhere safe to pair another device.",
            )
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
                    Text("Copy recovery key")
                }
            }
            if (importingKey) {
                OutlinedTextField(
                    value = importKeyInput,
                    onValueChange = onImportKeyInput,
                    modifier = Modifier.fillMaxWidth().padding(top = 8.dp),
                    enabled = !importBusy,
                    singleLine = true,
                    label = { Text("Recovery key") },
                    placeholder = { Text("TRXK-...") },
                )
                importKeyError?.let { ErrorText(it) }
                PrimaryButton(
                    "Import & resync",
                    onSubmitImportKey,
                    Modifier.padding(top = 12.dp),
                    enabled = importKeyInput.trim().isNotEmpty(),
                    busy = importBusy,
                )
                TextButton(onClick = onCancelImportKey, enabled = !importBusy) { Text("Cancel") }
            } else {
                TextButton(onClick = onStartImportKey) { Text("Import recovery key") }
            }
        }

        FieldLabel("Watched senders and apps", Modifier.padding(top = 32.dp))
        HintText("Only notices from these are kept. Watching one moves nothing: a reminder's own “Notices about this” decides what may be proposed.")
        watchedError?.let { ErrorText("Couldn't load them: $it") }
        if (watchedLoading) {
            Text("Loading…", Modifier.padding(top = 8.dp), color = TaskRxColors.Secondary)
        }
        for (source in watchedSources) {
            Row(Modifier.fillMaxWidth().padding(top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text(source.label, fontWeight = FontWeight.SemiBold)
                    Text(
                        if (source.kind == SourceKind.Email) source.value else "App · ${source.value}",
                        color = TaskRxColors.Secondary,
                    )
                }
                TextButton(onClick = { onRemoveSource(source) }) { Text("Remove", color = TaskRxColors.Error) }
            }
        }
        if (adding) {
            FieldLabel("What to watch")
            ChoiceRow(
                listOf(SourceKind.Email to "Email sender", SourceKind.App to "App"),
                newKind,
                onNewKind,
            )
            OutlinedTextField(
                value = newValue,
                onValueChange = onNewValue,
                modifier = Modifier.fillMaxWidth().padding(top = 8.dp),
                singleLine = true,
                placeholder = { Text(if (newKind == SourceKind.Email) "waste@city.example" else "com.example.app") },
            )
            OutlinedTextField(
                value = newLabel,
                onValueChange = onNewLabel,
                modifier = Modifier.fillMaxWidth().padding(top = 8.dp),
                singleLine = true,
                placeholder = { Text("A name you'll recognise") },
            )
            PrimaryButton("Watch it", onSaveSource, Modifier.padding(top = 16.dp), enabled = canSaveSource)
            TextButton(onClick = onCancelAdd, modifier = Modifier.padding(top = 8.dp)) { Text("Cancel") }
        } else {
            TextButton(onClick = onStartAdd, Modifier.padding(top = 8.dp)) { Text("+ Add a sender or app") }
        }

        FieldLabel("Notifications", Modifier.padding(top = 32.dp))
        HintText(
            "With notification access, TaskRx sees every notification and keeps a package name from each. " +
                "It reads the text only of an app you watch below.",
        )
        Row(Modifier.fillMaxWidth().padding(top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text(if (listenerAllowed) "On" else "Off", fontWeight = FontWeight.SemiBold)
                Text(
                    if (listenerAllowed) "TaskRx can read app notifications." else "TaskRx cannot read app notifications yet.",
                    color = TaskRxColors.Secondary,
                )
            }
            TextButton(onClick = onOpenListenerSettings) { Text(if (listenerAllowed) "Change" else "Turn on") }
        }
        if (seenApps.isNotEmpty()) {
            FieldLabel("Apps seen recently", Modifier.padding(top = 16.dp))
            HintText("Approve one to keep its notices. Until you do, TaskRx has kept only the package name.")
            for (app in seenApps) {
                Row(Modifier.fillMaxWidth().padding(top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(app, Modifier.weight(1f))
                    TextButton(onClick = { onApproveSeenApp(app) }) { Text("Watch") }
                }
            }
        }
    }
}

/** "5 minutes", "1 hour": a snooze length as the list shows it. */
fun snoozeLabel(minutes: Int): String = if (minutes == 60) "1 hour" else "$minutes minutes"
