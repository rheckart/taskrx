package com.taskrx.core.barcode

import com.taskrx.core.internal.toDomain
import uniffi.taskrx_core.formatNdc11 as ffiFormatNdc11
import uniffi.taskrx_core.parseNdcBarcode as ffiParseNdcBarcode
import uniffi.taskrx_core.validateGs1CheckDigit as ffiValidateGs1CheckDigit

enum class NdcBarcodeFormat {
    Ndc11,
    Ndc11Hyphenated,
    Ndc10Hyphenated442,
    Ndc10Hyphenated532,
    Ndc10Hyphenated541,
    Ndc10Raw,
    UpcA,
    Ean13,
    Gtin14,
    Gs1DataMatrix,
}

enum class NdcErrorKind {
    Empty,
    InvalidFormat,
    InvalidCheckDigit,
    NotUsNdcPrefix,
}

data class NdcNormalization(
    val format: NdcBarcodeFormat,
    val canonicalNdc11: String?,
    val candidatesNdc11: List<String>,
    val formattedCandidates: List<String>,
    val rawNdc10: String?,
)

sealed interface NdcParseResult {
    data class Valid(val normalization: NdcNormalization) : NdcParseResult

    data class Invalid(val kind: NdcErrorKind, val reason: String) : NdcParseResult
}

/** Parses and normalizes a US NDC barcode or text string into 11-digit NDC candidate(s). */
fun parseNdcBarcode(raw: String): NdcParseResult = ffiParseNdcBarcode(raw).toDomain()

/** Formats a raw 11-digit NDC string into `5-4-2` hyphenated form, or null if malformed. */
fun formatNdc11(ndc11: String): String? = ffiFormatNdc11(ndc11)

/** Validates a GS1 Mod-10 check digit for UPC-A (12), EAN-13 (13), or GTIN-14 (14) digits. */
fun validateGs1CheckDigit(digits: String): Boolean = ffiValidateGs1CheckDigit(digits)
