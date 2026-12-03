package com.taskrx.mobile.ui.settings

import android.util.Log
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.taskrx.core.domain.SourceKind
import com.taskrx.core.domain.WatchedSource
import com.taskrx.core.domain.normalizeSourceValue
import com.taskrx.mobile.AppContainer
import com.taskrx.mobile.auth.AuthResult
import com.taskrx.mobile.data.CreateWatchedSourceInput
import com.taskrx.mobile.ui.components.ToastKind
import com.taskrx.mobile.ui.components.ToastRequest
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

data class SettingsState(
    val sources: List<WatchedSource> = emptyList(),
    val loading: Boolean = true,
    val error: String? = null,
    val adding: Boolean = false,
    val kind: SourceKind = SourceKind.Email,
    val value: String = "",
    val label: String = "",
    /** Packages the listener has seen that are not watched yet: the approval list. */
    val seenApps: List<String> = emptyList(),
    /** Whether the person has granted notification access; the listener road is inert without it. */
    val listenerAllowed: Boolean = false,
    /** Sync & E2EE Encryption section state. */
    val syncConfigured: Boolean = false,
    val signedIn: Boolean = false,
    val recoveryKey: String? = null,
    val importingKey: Boolean = false,
    val importKeyInput: String = "",
    val importKeyError: String? = null,
    val importBusy: Boolean = false,
) {
    /** The canonical spelling of the address or package, or null when it is not one. */
    val normalizedValue: String? get() = normalizeSourceValue(kind, value)
    val canSave: Boolean get() = normalizedValue != null && label.trim().isNotEmpty()
}

/**
 * Settings view model: watched sources, notification listener access, and E2EE recovery key
 * inspection/import.
 */
class SettingsViewModel(
    private val app: AppContainer,
    private val log: (String, Throwable) -> Unit = { what, e -> Log.e("settings", what, e) },
    private val toast: (ToastRequest) -> Unit = app.toaster::show,
) : ViewModel() {
    private val mutable = MutableStateFlow(SettingsState())
    val state: StateFlow<SettingsState> = mutable

    fun refresh(): Job =
        viewModelScope.launch {
            try {
                val sources = app.watchSources.list(app.session.userId)
                val watchedPackages = sources.filter { it.kind == SourceKind.App }.map { it.value }.toSet()
                val seen = app.seenApps.seen().filterNot { it in watchedPackages }.sorted()
                mutable.update {
                    it.copy(
                        sources = sources,
                        seenApps = seen,
                        listenerAllowed = app.notifications.platform.notificationListenerAllowed(),
                        syncConfigured = app.auth.configured,
                        signedIn = app.session.signedInUserId != null,
                        recoveryKey = app.auth.recoveryKey() ?: app.keyStore.recoveryKey(),
                        error = null,
                    )
                }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                mutable.update { it.copy(error = e.message ?: "Unknown error") }
            } finally {
                mutable.update { it.copy(loading = false) }
            }
        }

    fun openListenerSettings() {
        app.notifications.platform.openNotificationListenerSettings()
    }

    fun approveSeenApp(packageName: String): Job =
        viewModelScope.launch {
            try {
                app.watchSources.create(
                    CreateWatchedSourceInput(
                        userId = app.session.userId,
                        kind = SourceKind.App,
                        value = packageName,
                        label = packageName,
                    ),
                )
                toast(ToastRequest("Watching that app now", ToastKind.Success))
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                log("approving a seen app failed", e)
                toast(ToastRequest("Couldn't approve that", ToastKind.Error))
            }
            refresh()
        }

    fun startAdd() = mutable.update { it.copy(adding = true, kind = SourceKind.Email, value = "", label = "") }

    fun cancelAdd() = mutable.update { it.copy(adding = false) }

    fun setKind(kind: SourceKind) = mutable.update { it.copy(kind = kind, value = "") }

    fun setValue(value: String) = mutable.update { it.copy(value = value) }

    fun setLabel(label: String) = mutable.update { it.copy(label = label) }

    fun saveSource(): Job =
        viewModelScope.launch {
            val current = mutable.value
            val value = current.normalizedValue
            if (!current.canSave || value == null) return@launch
            try {
                app.watchSources.create(
                    CreateWatchedSourceInput(
                        userId = app.session.userId,
                        kind = current.kind,
                        value = value,
                        label = current.label.trim(),
                    ),
                )
                mutable.update { it.copy(adding = false, value = "", label = "") }
                toast(ToastRequest("Watching that now", ToastKind.Success))
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                log("adding a watched source failed", e)
                toast(ToastRequest("Couldn't add that", ToastKind.Error))
            }
            refresh()
        }

    fun remove(source: WatchedSource): Job =
        viewModelScope.launch {
            try {
                app.watchSources.remove(source.id)
                toast(ToastRequest("No longer watching that", ToastKind.Info))
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                log("removing a watched source failed", e)
                toast(ToastRequest("Couldn't remove that", ToastKind.Error))
            }
            refresh()
        }

    fun onRecoveryKeyCopied() {
        toast(ToastRequest("Recovery key copied", ToastKind.Info))
    }

    fun startImportRecoveryKey() =
        mutable.update { it.copy(importingKey = true, importKeyInput = "", importKeyError = null) }

    fun cancelImportRecoveryKey() =
        mutable.update { it.copy(importingKey = false, importKeyInput = "", importKeyError = null) }

    fun setImportRecoveryKeyInput(value: String) =
        mutable.update { it.copy(importKeyInput = value, importKeyError = null) }

    fun importRecoveryKey(): Job =
        viewModelScope.launch {
            val trimmed = mutable.value.importKeyInput.trim()
            if (trimmed.isEmpty()) {
                mutable.update { it.copy(importKeyError = "Enter your recovery key.") }
                return@launch
            }
            mutable.update { it.copy(importBusy = true, importKeyError = null) }
            try {
                if (app.auth.configured) {
                    when (val result = app.auth.importRecoveryKey(trimmed)) {
                        AuthResult.Ok -> Unit
                        is AuthResult.Failed -> {
                            mutable.update { it.copy(importBusy = false, importKeyError = result.message) }
                            return@launch
                        }
                    }
                } else {
                    val imported = app.keyStore.importRecoveryKey(trimmed)
                    app.reopenEventStore(imported)
                }
                app.sync?.syncNow()
                mutable.update {
                    it.copy(
                        importingKey = false,
                        importKeyInput = "",
                        importKeyError = null,
                        importBusy = false,
                        recoveryKey = app.auth.recoveryKey() ?: app.keyStore.recoveryKey(),
                    )
                }
                toast(ToastRequest("Recovery key imported", ToastKind.Success))
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                log("importing recovery key failed", e)
                mutable.update {
                    it.copy(importBusy = false, importKeyError = e.message ?: "Invalid recovery key.")
                }
            }
        }
}
