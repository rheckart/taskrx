package com.taskrx.core.domain

import com.taskrx.core.internal.ffiCall
import com.taskrx.core.internal.parseJsonArray
import com.taskrx.core.internal.toDomain
import com.taskrx.core.internal.toFfi
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import uniffi.taskrx_core.PauseWindow as FfiPauseWindow
import uniffi.taskrx_core.addPause as ffiAddPause
import uniffi.taskrx_core.isPausedAt as ffiIsPausedAt
import uniffi.taskrx_core.livePause as ffiLivePause
import uniffi.taskrx_core.pausesFromJson as ffiPausesFromJson
import uniffi.taskrx_core.pausesToJson as ffiPausesToJson
import uniffi.taskrx_core.resumePause as ffiResumePause

/**
 * The moments in `[from, until)` do not exist for the Reminder that carries this. [until] is
 * null while the person has not said when they will resume.
 */
data class PauseWindow(val from: Long, val until: Long? = null) {
    init {
        require(until == null || until > from) { "A pause must end after it starts." }
    }
}

/** Whether [instant] falls inside any of [windows]: the start counts, the end does not. */
fun isPausedAt(windows: List<PauseWindow>, instant: Long): Boolean =
    ffiIsPausedAt(windows.map(PauseWindow::toFfi), instant)

/** The window that has not finished as of [now]: one running, or one that starts later. */
fun livePause(windows: List<PauseWindow>, now: Long): PauseWindow? =
    ffiLivePause(windows.map(PauseWindow::toFfi), now)?.toDomain()

/**
 * [windows] with a new pause added.
 *
 * @throws IllegalArgumentException when one is already running or waiting to start, or invalid bounds.
 */
fun addPause(windows: List<PauseWindow>, from: Long, until: Long?, now: Long): List<PauseWindow> =
    ffiCall { ffiAddPause(windows.map(PauseWindow::toFfi), from, until, now) }.map(FfiPauseWindow::toDomain)

/** [windows] after the person resumes at [now]. */
fun resumePause(windows: List<PauseWindow>, now: Long): List<PauseWindow> =
    ffiResumePause(windows.map(PauseWindow::toFfi), now).map(FfiPauseWindow::toDomain)

fun pausesToJson(windows: List<PauseWindow>): JsonArray =
    parseJsonArray(ffiCall { ffiPausesToJson(windows.map(PauseWindow::toFfi)) })

/** Reads [value] back, or returns an empty list for anything that is not a well-formed array of windows. */
fun pausesFromJson(value: JsonElement?): List<PauseWindow> =
    ffiPausesFromJson(value?.toString()).map(FfiPauseWindow::toDomain)
