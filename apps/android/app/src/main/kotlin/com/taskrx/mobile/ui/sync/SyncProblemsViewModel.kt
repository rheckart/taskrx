package com.taskrx.mobile.ui.sync

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.taskrx.core.sync.SyncBadge
import com.taskrx.mobile.AppContainer
import com.taskrx.mobile.R
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

data class SyncProblemsState(
    val pendingCount: Long = 0L,
    val lastError: String? = null,
    val badge: SyncBadge = SyncBadge.Synced,
    val loading: Boolean = true,
    val syncing: Boolean = false,
)

/** Shows pending encrypted events and any recent Relay sync error, with manual retry. */
class SyncProblemsViewModel(private val app: AppContainer) : ViewModel() {
    private val mutable = MutableStateFlow(SyncProblemsState())
    val state: StateFlow<SyncProblemsState> = mutable

    init {
        val sync = app.sync
        if (sync != null) {
            viewModelScope.launch {
                combine(sync.pendingCount, sync.lastError, sync.badge) { pending, err, badge ->
                    Triple(pending, err, badge)
                }.collect { (pending, err, badge) ->
                    mutable.update {
                        it.copy(
                            pendingCount = pending,
                            lastError = err,
                            badge = badge,
                            loading = false,
                        )
                    }
                }
            }
        }
    }

    fun refresh(): Job =
        viewModelScope.launch {
            try {
                val pending = app.sync?.pendingCount?.value ?: app.eventStore.pendingCount()
                val err = app.sync?.lastError?.value
                val badge = app.sync?.badge?.value ?: SyncBadge.Synced
                mutable.update {
                    it.copy(
                        pendingCount = pending,
                        lastError = err,
                        badge = badge,
                        loading = false,
                    )
                }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                mutable.update {
                    it.copy(lastError = e.message ?: app.appContext.getString(R.string.sync_error_unknown), loading = false)
                }
            }
        }

    fun syncNow(): Job =
        viewModelScope.launch {
            mutable.update { it.copy(syncing = true) }
            try {
                val sync = app.sync
                if (sync != null) {
                    sync.syncNow()
                    mutable.update {
                        it.copy(
                            pendingCount = sync.pendingCount.value,
                            lastError = sync.lastError.value,
                            badge = sync.badge.value,
                        )
                    }
                } else {
                    mutable.update { it.copy(pendingCount = app.eventStore.pendingCount(), lastError = null) }
                }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                mutable.update { it.copy(lastError = e.message ?: app.appContext.getString(R.string.sync_error_sync_failed)) }
            } finally {
                mutable.update { it.copy(syncing = false) }
            }
        }
}
