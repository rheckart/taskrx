package com.taskrx.mobile.ui.scan

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.taskrx.core.barcode.NdcErrorKind
import com.taskrx.core.barcode.NdcNormalization
import com.taskrx.core.barcode.NdcParseResult
import com.taskrx.core.barcode.formatNdc11
import com.taskrx.core.barcode.parseNdcBarcode
import com.taskrx.mobile.sync.NdcCandidate
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

/** Fields handed back from a barcode scan (or manual fallback) to the medication form. */
data class ScanPrefill(
    val name: String,
    val dosage: String? = null,
    val rxcui: String? = null,
)

sealed interface ScanStatus {
    data object Ready : ScanStatus

    data class ParseError(
        val raw: String,
        val kind: NdcErrorKind,
        val message: String,
    ) : ScanStatus

    data class LookingUp(
        val raw: String,
        val normalization: NdcNormalization,
    ) : ScanStatus

    data class SingleMatch(
        val normalization: NdcNormalization,
        val candidate: NdcCandidate,
    ) : ScanStatus

    data class MultipleMatches(
        val normalization: NdcNormalization,
        val candidates: List<NdcCandidate>,
    ) : ScanStatus

    data class NoMatches(
        val normalization: NdcNormalization,
    ) : ScanStatus

    data class Offline(
        val normalization: NdcNormalization,
    ) : ScanStatus

    data class LookupFailed(
        val normalization: NdcNormalization,
        val message: String,
    ) : ScanStatus
}

data class ScanState(
    val manualNdc: String = "",
    val fallbackName: String = "",
    val status: ScanStatus = ScanStatus.Ready,
) {
    /** Camera frames are consumed only while ready or recovering from a parse error. */
    val cameraScanningActive: Boolean
        get() = status is ScanStatus.Ready || status is ScanStatus.ParseError

    val canSubmitManual: Boolean
        get() = manualNdc.trim().isNotEmpty() && status !is ScanStatus.LookingUp
}

/** Human-readable NDC representation for status cards and offline fallbacks. */
fun displayNdcLabel(normalization: NdcNormalization): String {
    val canonical = normalization.canonicalNdc11?.let { formatNdc11(it) ?: it }
    if (canonical != null) return canonical
    if (normalization.formattedCandidates.isNotEmpty()) {
        return normalization.formattedCandidates.joinToString(" · ")
    }
    return normalization.candidatesNdc11.joinToString(" · ") { formatNdc11(it) ?: it }
}

/** Formats a raw or hyphenated candidate NDC cleanly when possible. */
fun formatCandidateNdc(ndc: String): String = formatNdc11(ndc) ?: ndc

fun parseErrorMessage(kind: NdcErrorKind, reason: String): String =
    when (kind) {
        NdcErrorKind.Empty -> "Enter or scan an NDC barcode."
        NdcErrorKind.InvalidCheckDigit ->
            "Barcode check digit is invalid. Try scanning again or enter the NDC printed on the bottle."
        NdcErrorKind.NotUsNdcPrefix ->
            "This barcode is not a US medication NDC. Enter the NDC printed on the bottle instead."
        NdcErrorKind.InvalidFormat ->
            reason.ifBlank { "That doesn\u2019t look like a valid 10- or 11-digit NDC." }
    }

/**
 * Coordinates NDC barcode parsing (via `:core`'s [parseNdcBarcode]) and RxNorm NDC lookup.
 *
 * Safety invariant: never silently guesses when multiple RxNorm candidates match a normalized
 * NDC — every candidate is surfaced for explicit selection by the person, and even a single
 * match requires confirmation before prefilling the medication form.
 */
class ScanViewModel(
    private val ndcLookup: NdcLookupService,
) : ViewModel() {
    private val mutable = MutableStateFlow(ScanState())
    val state: StateFlow<ScanState> = mutable

    private var lookupJob: Job? = null
    private var lastRejectedCameraValue: String? = null

    fun setManualNdc(value: String) {
        mutable.update { it.copy(manualNdc = value) }
    }

    fun setFallbackName(name: String) {
        mutable.update { it.copy(fallbackName = name) }
    }

    fun submitManualNdc(): Job = processBarcode(mutable.value.manualNdc, fromCamera = false)

    fun onCameraBarcodeDetected(raw: String): Job? {
        if (!mutable.value.cameraScanningActive) return null
        val trimmed = raw.trim()
        if (trimmed.isEmpty() || trimmed == lastRejectedCameraValue) return null
        return processBarcode(trimmed, fromCamera = true)
    }

    fun processBarcode(raw: String, fromCamera: Boolean = false): Job {
        lookupJob?.cancel()
        val trimmed = raw.trim()
        return when (val parsed = parseNdcBarcode(trimmed)) {
            is NdcParseResult.Invalid -> {
                if (fromCamera) lastRejectedCameraValue = trimmed
                mutable.update {
                    it.copy(
                        status = ScanStatus.ParseError(
                            raw = trimmed,
                            kind = parsed.kind,
                            message = parseErrorMessage(parsed.kind, parsed.reason),
                        ),
                    )
                }
                Job().apply { complete() }
            }
            is NdcParseResult.Valid -> {
                lastRejectedCameraValue = null
                val normalization = parsed.normalization
                mutable.update {
                    it.copy(status = ScanStatus.LookingUp(raw = trimmed, normalization = normalization))
                }
                val job =
                    viewModelScope.launch {
                        val nextStatus =
                            try {
                                when (val outcome = ndcLookup.lookup(normalization.candidatesNdc11)) {
                                    NdcLookupOutcome.Offline -> ScanStatus.Offline(normalization)
                                    is NdcLookupOutcome.Failed -> ScanStatus.LookupFailed(normalization, outcome.message)
                                    is NdcLookupOutcome.Found ->
                                        when (outcome.candidates.size) {
                                            0 -> ScanStatus.NoMatches(normalization)
                                            1 -> ScanStatus.SingleMatch(normalization, outcome.candidates.single())
                                            else -> ScanStatus.MultipleMatches(normalization, outcome.candidates)
                                        }
                                }
                            } catch (e: CancellationException) {
                                throw e
                            } catch (e: Exception) {
                                ScanStatus.LookupFailed(normalization, e.message ?: "Lookup failed")
                            }
                        mutable.update { it.copy(status = nextStatus) }
                    }
                lookupJob = job
                job
            }
        }
    }

    fun scanAgain() {
        lookupJob?.cancel()
        lookupJob = null
        lastRejectedCameraValue = null
        mutable.update { it.copy(status = ScanStatus.Ready) }
    }

    fun prefillFromCandidate(candidate: NdcCandidate): ScanPrefill =
        ScanPrefill(
            name = candidate.name.trim(),
            dosage = candidate.strength?.trim()?.ifEmpty { null },
            rxcui = candidate.rxcui.trim().ifEmpty { null },
        )

    fun prefillFromFallback(): ScanPrefill =
        ScanPrefill(
            name = mutable.value.fallbackName.trim(),
            dosage = null,
            rxcui = null,
        )
}
