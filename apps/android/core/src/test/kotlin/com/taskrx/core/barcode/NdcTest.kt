package com.taskrx.core.barcode

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertIs
import kotlin.test.assertNull
import kotlin.test.assertTrue

class NdcTest {
    @Test
    fun `normalizes all 10-digit and 11-digit hyphenated and raw layouts`() {
        val r442 = assertIs<NdcParseResult.Valid>(parseNdcBarcode("0071-0155-23")).normalization
        assertEquals(NdcBarcodeFormat.Ndc10Hyphenated442, r442.format)
        assertEquals("00071015523", r442.canonicalNdc11)
        assertEquals(listOf("00071015523"), r442.candidatesNdc11)
        assertEquals(listOf("00071-0155-23"), r442.formattedCandidates)
        assertEquals("0071015523", r442.rawNdc10)

        val r532 = assertIs<NdcParseResult.Valid>(parseNdcBarcode("12345-678-90")).normalization
        assertEquals(NdcBarcodeFormat.Ndc10Hyphenated532, r532.format)
        assertEquals("12345067890", r532.canonicalNdc11)

        val r541 = assertIs<NdcParseResult.Valid>(parseNdcBarcode("12345-6789-1")).normalization
        assertEquals(NdcBarcodeFormat.Ndc10Hyphenated541, r541.format)
        assertEquals("12345678901", r541.canonicalNdc11)

        val r11h = assertIs<NdcParseResult.Valid>(parseNdcBarcode("00071-0155-23")).normalization
        assertEquals(NdcBarcodeFormat.Ndc11Hyphenated, r11h.format)
        assertEquals("00071015523", r11h.canonicalNdc11)
        assertNull(r11h.rawNdc10)

        val r11 = assertIs<NdcParseResult.Valid>(parseNdcBarcode("00071015523")).normalization
        assertEquals(NdcBarcodeFormat.Ndc11, r11.format)
        assertEquals("00071015523", r11.canonicalNdc11)

        val r10 = assertIs<NdcParseResult.Valid>(parseNdcBarcode("0071015523")).normalization
        assertEquals(NdcBarcodeFormat.Ndc10Raw, r10.format)
        assertNull(r10.canonicalNdc11)
        assertEquals(listOf("00071015523", "00710015523", "00710155203"), r10.candidatesNdc11)

        assertEquals("00071-0155-23", formatNdc11("00071015523"))
        assertNull(formatNdc11("bad"))
    }

    @Test
    fun `parses upc-a ean-13 gtin-14 gs1 datamatrix and rejects errors cleanly`() {
        val expected = listOf("00071015523", "00710015523", "00710155203")

        assertTrue(validateGs1CheckDigit("300710155237"))
        assertFalse(validateGs1CheckDigit("300710155238"))

        val upc = assertIs<NdcParseResult.Valid>(parseNdcBarcode("300710155237")).normalization
        assertEquals(NdcBarcodeFormat.UpcA, upc.format)
        assertNull(upc.canonicalNdc11)
        assertEquals(expected, upc.candidatesNdc11)

        val ean = assertIs<NdcParseResult.Valid>(parseNdcBarcode("0300710155237")).normalization
        assertEquals(NdcBarcodeFormat.Ean13, ean.format)
        assertEquals(expected, ean.candidatesNdc11)

        val gtin = assertIs<NdcParseResult.Valid>(parseNdcBarcode("00300710155237")).normalization
        assertEquals(NdcBarcodeFormat.Gtin14, gtin.format)
        assertEquals(expected, gtin.candidatesNdc11)

        val gs1 = assertIs<NdcParseResult.Valid>(parseNdcBarcode("(01)00300710155237(17)261231")).normalization
        assertEquals(NdcBarcodeFormat.Gs1DataMatrix, gs1.format)
        assertEquals(expected, gs1.candidatesNdc11)

        val empty = assertIs<NdcParseResult.Invalid>(parseNdcBarcode("   "))
        assertEquals(NdcErrorKind.Empty, empty.kind)
        assertTrue(empty.reason.isNotEmpty())

        val badFmt = assertIs<NdcParseResult.Invalid>(parseNdcBarcode("123-45-678"))
        assertEquals(NdcErrorKind.InvalidFormat, badFmt.kind)

        val badCd = assertIs<NdcParseResult.Invalid>(parseNdcBarcode("300710155238"))
        assertEquals(NdcErrorKind.InvalidCheckDigit, badCd.kind)

        val nonUs = assertIs<NdcParseResult.Invalid>(parseNdcBarcode("012345678905"))
        assertEquals(NdcErrorKind.NotUsNdcPrefix, nonUs.kind)
    }
}
