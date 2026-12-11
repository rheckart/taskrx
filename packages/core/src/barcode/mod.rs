//! US NDC barcode parsing and 11-digit normalization.
//!
//! Supports hyphenated 10-digit (`4-4-2`, `5-3-2`, `5-4-1`) and 11-digit (`5-4-2`) NDCs,
//! raw 10-digit and 11-digit NDCs, UPC-A (12 digits), EAN-13 (13 digits), raw GTIN-14 (14 digits),
//! and GS1 DataMatrix / GS1-128 payloads carrying AI `01` GTIN-14.
//!
//! When an unhyphenated 10-digit NDC is ambiguous across the three FDA 10-to-11 layouts
//! (`4-4-2`, `5-3-2`, `5-4-1`), all distinct 11-digit candidates are returned with
//! `canonical_ndc11 = None` so lookups and UI never silently guess.
//! Kotlin: `core/barcode/Ndc.kt`.

use serde::{Deserialize, Serialize};

/// Input barcode / text representation recognized by [`parse_ndc_barcode`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, uniffi::Enum)]
#[serde(rename_all = "camelCase")]
pub enum NdcBarcodeFormat {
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

/// Structured rejection category returned inside [`NdcParseResult::Invalid`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, uniffi::Enum)]
#[serde(rename_all = "camelCase")]
pub enum NdcErrorKind {
    Empty,
    InvalidFormat,
    InvalidCheckDigit,
    NotUsNdcPrefix,
}

/// Normalized US NDC output.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
#[serde(rename_all = "camelCase")]
pub struct NdcNormalization {
    pub format: NdcBarcodeFormat,
    /// Unambiguous 11-digit NDC (digits only), or `None` when an unhyphenated 10-digit source
    /// expands into multiple distinct 4-4-2 / 5-3-2 / 5-4-1 candidates.
    pub canonical_ndc11: Option<String>,
    /// All distinct normalized 11-digit NDC candidates (1 when unambiguous, up to 3 when ambiguous).
    pub candidates_ndc11: Vec<String>,
    /// Hyphenated `5-4-2` display forms matching `candidates_ndc11` 1-to-1.
    pub formatted_candidates: Vec<String>,
    /// Underlying 10-digit NDC body when derived from a 10-digit or UPC-A/EAN-13/GTIN-14 code.
    pub raw_ndc10: Option<String>,
}

/// Structured result of [`parse_ndc_barcode`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum NdcParseResult {
    Valid { normalization: NdcNormalization },
    Invalid { kind: NdcErrorKind, reason: String },
}

fn is_ascii_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// Formats a raw 11-digit NDC string into canonical `5-4-2` hyphenated display form
/// (`XXXXX-XXXX-XX`). Returns `None` if `ndc11` is not exactly 11 ASCII digits.
pub fn format_ndc11(ndc11: &str) -> Option<String> {
    if ndc11.len() != 11 || !is_ascii_digits(ndc11) {
        return None;
    }
    Some(format!(
        "{}-{}-{}",
        &ndc11[0..5],
        &ndc11[5..9],
        &ndc11[9..11]
    ))
}

/// Validates a GS1 Mod-10 check digit for UPC-A (12 digits), EAN-13 (13 digits), or
/// GTIN-14 (14 digits).
pub fn validate_gs1_check_digit(digits: &str) -> bool {
    if !matches!(digits.len(), 12..=14) || !is_ascii_digits(digits) {
        return false;
    }
    let bytes = digits.as_bytes();
    let check = u32::from(bytes[bytes.len() - 1] - b'0');
    let mut sum: u32 = 0;
    for (pos_from_right, &b) in bytes[..bytes.len() - 1].iter().rev().enumerate() {
        let d = u32::from(b - b'0');
        let weight = if pos_from_right % 2 == 0 { 3 } else { 1 };
        sum += d * weight;
    }
    let expected = (10 - (sum % 10)) % 10;
    check == expected
}

fn expand_ndc10_candidates(ndc10: &str) -> Vec<String> {
    debug_assert_eq!(ndc10.len(), 10);
    // FDA 10-to-11 zero-padding rules:
    //   4-4-2 -> 0 + [0..4] + [4..8] + [8..10]
    //   5-3-2 -> [0..5] + 0 + [5..8] + [8..10]
    //   5-4-1 -> [0..5] + [5..9] + 0 + [9..10]
    let raw_candidates = [
        format!("0{ndc10}"),
        format!("{}0{}", &ndc10[0..5], &ndc10[5..10]),
        format!("{}0{}", &ndc10[0..9], &ndc10[9..10]),
    ];
    let mut unique = Vec::with_capacity(3);
    for cand in raw_candidates {
        if !unique.contains(&cand) {
            unique.push(cand);
        }
    }
    unique
}

fn build_valid_single(
    format: NdcBarcodeFormat,
    ndc11: String,
    raw_ndc10: Option<String>,
) -> NdcParseResult {
    let formatted = format_ndc11(&ndc11).expect("ndc11 is always 11 ASCII digits");
    NdcParseResult::Valid {
        normalization: NdcNormalization {
            format,
            canonical_ndc11: Some(ndc11.clone()),
            candidates_ndc11: vec![ndc11],
            formatted_candidates: vec![formatted],
            raw_ndc10,
        },
    }
}

fn build_valid_ambiguous(format: NdcBarcodeFormat, ndc10: &str) -> NdcParseResult {
    let candidates = expand_ndc10_candidates(ndc10);
    let formatted = candidates
        .iter()
        .map(|c| format_ndc11(c).expect("candidate is always 11 ASCII digits"))
        .collect();
    let canonical = if candidates.len() == 1 {
        Some(candidates[0].clone())
    } else {
        None
    };
    NdcParseResult::Valid {
        normalization: NdcNormalization {
            format,
            canonical_ndc11: canonical,
            candidates_ndc11: candidates,
            formatted_candidates: formatted,
            raw_ndc10: Some(ndc10.to_string()),
        },
    }
}

fn invalid(kind: NdcErrorKind, reason: impl Into<String>) -> NdcParseResult {
    NdcParseResult::Invalid {
        kind,
        reason: reason.into(),
    }
}

fn strip_aim_symbology_prefix(s: &str) -> &str {
    let bytes = s.as_bytes();
    if bytes.len() >= 3
        && bytes[0] == b']'
        && bytes[1].is_ascii_alphabetic()
        && bytes[2].is_ascii_alphanumeric()
    {
        &s[3..]
    } else {
        s
    }
}

fn strip_ndc_label_prefix(s: &str) -> &str {
    let bytes = s.as_bytes();
    if bytes.len() >= 4
        && bytes[0..3].eq_ignore_ascii_case(b"NDC")
        && (bytes[3] == b':' || bytes[3].is_ascii_whitespace())
    {
        s[4..].trim_start_matches(|c: char| c == ':' || c.is_ascii_whitespace())
    } else {
        s
    }
}

/// Extracts a 14-digit GTIN from a GS1 DataMatrix / GS1-128 string carrying AI `01`.
/// Returns:
/// - `Ok(Some(gtin14))` when a well-formed AI `01` GTIN-14 was found
/// - `Ok(None)` when the input does not look like a GS1 DataMatrix payload
/// - `Err(reason)` when the input explicitly contains a malformed GS1 AI `01`
fn extract_gs1_gtin14(s: &str) -> Result<Option<&str>, String> {
    let cleaned = strip_aim_symbology_prefix(s).trim_start_matches('\u{001D}');

    // Parenthesized human-readable GS1 format: `(01)00300690151014...`
    if let Some(pos) = cleaned.find("(01)") {
        let after = &cleaned[pos + 4..];
        if after.len() < 14 {
            return Err("GS1 AI (01) GTIN-14 is truncated (expected 14 digits)".to_string());
        }
        let gtin = &after[..14];
        if !is_ascii_digits(gtin) {
            return Err("GS1 AI (01) GTIN-14 must contain 14 ASCII digits".to_string());
        }
        let trailing = &after[14..];
        if let Some(next) = trailing.chars().next()
            && next != '('
            && next != '\u{001D}'
            && !next.is_ascii_whitespace()
        {
            return Err("GS1 AI (01) GTIN-14 has unexpected trailing digits/characters".to_string());
        }
        return Ok(Some(gtin));
    }

    // Raw unparenthesized GS1 DataMatrix / GS1-128 starting with AI `01` + 14-digit GTIN-14.
    if let Some(after_ai) = cleaned.strip_prefix("01")
        && cleaned.len() >= 16
        && after_ai.len() >= 14
        && is_ascii_digits(&after_ai[..14])
    {
        return Ok(Some(&after_ai[..14]));
    }

    // AI `01` following an FNC1 / Group Separator (`\u{001D}`) inside a composite GS1 payload.
    for segment in cleaned.split('\u{001D}').skip(1) {
        if let Some(after_ai) = segment.strip_prefix("01")
            && after_ai.len() >= 14
            && is_ascii_digits(&after_ai[..14])
        {
            return Ok(Some(&after_ai[..14]));
        }
    }

    Ok(None)
}

fn parse_gtin14(gtin14: &str, format: NdcBarcodeFormat) -> NdcParseResult {
    if !validate_gs1_check_digit(gtin14) {
        return invalid(
            NdcErrorKind::InvalidCheckDigit,
            "Invalid GTIN-14 check digit",
        );
    }
    if &gtin14[1..3] != "03" {
        return invalid(
            NdcErrorKind::NotUsNdcPrefix,
            "GTIN-14 does not carry US NDC prefix '03'",
        );
    }
    build_valid_ambiguous(format, &gtin14[3..13])
}

fn parse_hyphenated_ndc(input: &str) -> NdcParseResult {
    let parts: Vec<&str> = input.split('-').collect();
    if parts.len() != 3 || !parts.iter().all(|p| is_ascii_digits(p)) {
        return invalid(
            NdcErrorKind::InvalidFormat,
            "Hyphenated NDC must have 3 numeric segments (4-4-2, 5-3-2, 5-4-1, or 5-4-2)",
        );
    }
    let (a, b, c) = (parts[0], parts[1], parts[2]);
    match (a.len(), b.len(), c.len()) {
        (5, 4, 2) => build_valid_single(
            NdcBarcodeFormat::Ndc11Hyphenated,
            format!("{a}{b}{c}"),
            None,
        ),
        (4, 4, 2) => build_valid_single(
            NdcBarcodeFormat::Ndc10Hyphenated442,
            format!("0{a}{b}{c}"),
            Some(format!("{a}{b}{c}")),
        ),
        (5, 3, 2) => build_valid_single(
            NdcBarcodeFormat::Ndc10Hyphenated532,
            format!("{a}0{b}{c}"),
            Some(format!("{a}{b}{c}")),
        ),
        (5, 4, 1) => build_valid_single(
            NdcBarcodeFormat::Ndc10Hyphenated541,
            format!("{a}{b}0{c}"),
            Some(format!("{a}{b}{c}")),
        ),
        _ => invalid(
            NdcErrorKind::InvalidFormat,
            format!(
                "Unsupported hyphenated NDC segment lengths {}-{}-{} (expected 4-4-2, 5-3-2, 5-4-1, or 5-4-2)",
                a.len(),
                b.len(),
                c.len()
            ),
        ),
    }
}

/// Parses and normalizes a US NDC barcode or text string into 11-digit NDC candidate(s).
pub fn parse_ndc_barcode(raw: &str) -> NdcParseResult {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return invalid(NdcErrorKind::Empty, "Barcode input is empty");
    }

    match extract_gs1_gtin14(trimmed) {
        Ok(Some(gtin14)) => return parse_gtin14(gtin14, NdcBarcodeFormat::Gs1DataMatrix),
        Err(reason) => return invalid(NdcErrorKind::InvalidFormat, reason),
        Ok(None) => {}
    }

    let cleaned = strip_ndc_label_prefix(trimmed);
    if cleaned.is_empty() {
        return invalid(NdcErrorKind::Empty, "Barcode input is empty");
    }

    if cleaned.contains('-') {
        return parse_hyphenated_ndc(cleaned);
    }

    if !is_ascii_digits(cleaned) {
        return invalid(
            NdcErrorKind::InvalidFormat,
            "Unrecognized NDC or barcode format",
        );
    }

    match cleaned.len() {
        11 => build_valid_single(NdcBarcodeFormat::Ndc11, cleaned.to_string(), None),
        10 => build_valid_ambiguous(NdcBarcodeFormat::Ndc10Raw, cleaned),
        12 => {
            if !validate_gs1_check_digit(cleaned) {
                return invalid(NdcErrorKind::InvalidCheckDigit, "Invalid UPC-A check digit");
            }
            if !cleaned.starts_with('3') {
                return invalid(
                    NdcErrorKind::NotUsNdcPrefix,
                    "UPC-A does not start with US NDC number system digit '3'",
                );
            }
            build_valid_ambiguous(NdcBarcodeFormat::UpcA, &cleaned[1..11])
        }
        13 => {
            if !validate_gs1_check_digit(cleaned) {
                return invalid(
                    NdcErrorKind::InvalidCheckDigit,
                    "Invalid EAN-13 check digit",
                );
            }
            if !cleaned.starts_with("03") {
                return invalid(
                    NdcErrorKind::NotUsNdcPrefix,
                    "EAN-13 does not start with US NDC prefix '03'",
                );
            }
            build_valid_ambiguous(NdcBarcodeFormat::Ean13, &cleaned[2..12])
        }
        14 => parse_gtin14(cleaned, NdcBarcodeFormat::Gtin14),
        len => invalid(
            NdcErrorKind::InvalidFormat,
            format!("Unsupported numeric barcode length {len} (expected 10, 11, 12, 13, or 14)"),
        ),
    }
}
