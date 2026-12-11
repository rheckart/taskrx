package com.taskrx.mobile.ui

import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import com.taskrx.core.barcode.NdcErrorKind
import com.taskrx.mobile.sync.FakeRelayTransport
import com.taskrx.mobile.sync.NdcCandidate
import com.taskrx.mobile.sync.RelayHttpException
import com.taskrx.mobile.ui.scan.NdcLookupOutcome
import com.taskrx.mobile.ui.scan.NdcLookupService
import com.taskrx.mobile.ui.scan.OfflineNdcLookup
import com.taskrx.mobile.ui.scan.RelayNdcLookup
import com.taskrx.mobile.ui.scan.ScanContent
import com.taskrx.mobile.ui.scan.ScanPrefill
import com.taskrx.mobile.ui.scan.ScanStatus
import com.taskrx.mobile.ui.scan.ScanViewModel
import com.taskrx.mobile.ui.scan.displayNdcLabel
import java.io.IOException
import java.time.Instant
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertIs
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.setMain
import org.junit.Rule
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

private val SCAN_NOW = Instant.parse("2026-08-06T09:00:00Z").toEpochMilli()

@RunWith(RobolectricTestRunner::class)
class ScanTest {
    @get:Rule val compose = createComposeRule()

    @OptIn(ExperimentalCoroutinesApi::class)
    private fun withMain(block: suspend () -> Unit) {
        Dispatchers.setMain(Dispatchers.Unconfined)
        try {
            runBlocking { block() }
        } finally {
            Dispatchers.resetMain()
        }
    }

    @Test
    fun `valid single match resolves to SingleMatch and builds prefill with name, strength, and rxcui`() =
        withMain {
            val seenNdcs = mutableListOf<List<String>>()
            val candidate =
                NdcCandidate(
                    rxcui = "861004",
                    name = "metformin hydrochloride 500 MG Oral Tablet",
                    ndc = "00093104801",
                    strength = "500 MG",
                    dosageForm = "Oral Tablet",
                )
            val vm =
                ScanViewModel(
                    NdcLookupService { ndcs ->
                        seenNdcs += ndcs
                        NdcLookupOutcome.Found(listOf(candidate))
                    },
                )

            vm.setManualNdc("00093-1048-01")
            vm.submitManualNdc().join()

            assertEquals(listOf(listOf("00093104801")), seenNdcs)
            val status = assertIs<ScanStatus.SingleMatch>(vm.state.value.status)
            assertEquals(candidate, status.candidate)
            assertEquals("00093-1048-01", displayNdcLabel(status.normalization))
            assertFalse(vm.state.value.cameraScanningActive, "camera pauses while showing a match")

            assertEquals(
                ScanPrefill(
                    name = "metformin hydrochloride 500 MG Oral Tablet",
                    dosage = "500 MG",
                    rxcui = "861004",
                ),
                vm.prefillFromCandidate(candidate),
            )
        }

    @Test
    fun `ambiguous 10-digit NDC with 2+ candidates returns MultipleMatches and never guesses`() =
        withMain {
            val seenNdcs = mutableListOf<List<String>>()
            val c1 = NdcCandidate("1001", "Drug Alpha 10 MG", "00093104801", "10 MG", "Oral Tablet")
            val c2 = NdcCandidate("1002", "Drug Beta 20 MG", "00930104801", "20 MG", "Oral Capsule")
            val vm =
                ScanViewModel(
                    NdcLookupService { ndcs ->
                        seenNdcs += ndcs
                        NdcLookupOutcome.Found(listOf(c1, c2))
                    },
                )

            // Raw 10-digit NDC is ambiguous across 4-4-2 / 5-3-2 / 5-4-1 splits; :core returns multiple candidates.
            vm.setManualNdc("0093104801")
            vm.submitManualNdc().join()

            assertTrue(seenNdcs.single().size >= 2, "ambiguous 10-digit NDC passes all candidates to Relay")
            val status = assertIs<ScanStatus.MultipleMatches>(vm.state.value.status)
            assertEquals(listOf(c1, c2), status.candidates)
            assertNull(status.normalization.canonicalNdc11)
        }

    @Test
    fun `invalid check digit and non-US NDC prefix report ParseError without calling lookup`() =
        withMain {
            var lookupCalls = 0
            val vm =
                ScanViewModel(
                    NdcLookupService {
                        lookupCalls++
                        NdcLookupOutcome.Found(emptyList())
                    },
                )

            // UPC-A with prefix 3 and intentionally bad check digit (last digit flipped)
            vm.onCameraBarcodeDetected("300931048019")?.join()
            val checkErr = assertIs<ScanStatus.ParseError>(vm.state.value.status)
            assertEquals(NdcErrorKind.InvalidCheckDigit, checkErr.kind)
            assertEquals(0, lookupCalls)

            // Repeated identical invalid camera frame is ignored until barcode changes or scanAgain is called
            assertNull(vm.onCameraBarcodeDetected("300931048019"))

            // Valid UPC-A check digit but non-US NDC prefix (starts with 0 instead of 3): 036000291452
            vm.onCameraBarcodeDetected("036000291452")?.join()
            val prefixErr = assertIs<ScanStatus.ParseError>(vm.state.value.status)
            assertEquals(NdcErrorKind.NotUsNdcPrefix, prefixErr.kind)
            assertEquals(0, lookupCalls)
        }

    @Test
    fun `offline and empty responses preserve normalized NDC and allow manual fallback without losing work`() =
        withMain {
            val offlineVm = ScanViewModel(OfflineNdcLookup)
            offlineVm.setManualNdc("00093-1048-01")
            offlineVm.submitManualNdc().join()

            val offline = assertIs<ScanStatus.Offline>(offlineVm.state.value.status)
            assertEquals("00093-1048-01", displayNdcLabel(offline.normalization))
            offlineVm.setFallbackName("  Metformin  ")
            assertEquals(ScanPrefill(name = "Metformin", dosage = null, rxcui = null), offlineVm.prefillFromFallback())

            val emptyVm = ScanViewModel(NdcLookupService { NdcLookupOutcome.Found(emptyList()) })
            emptyVm.setManualNdc("00093-1048-01")
            emptyVm.submitManualNdc().join()
            val empty = assertIs<ScanStatus.NoMatches>(emptyVm.state.value.status)
            assertEquals("00093-1048-01", displayNdcLabel(empty.normalization))

            emptyVm.scanAgain()
            assertEquals(ScanStatus.Ready, emptyVm.state.value.status)
            assertTrue(emptyVm.state.value.cameraScanningActive)
        }

    @Test
    fun `RelayNdcLookup distinguishes online, offline, 401, IOException, and 502`() =
        withMain {
            val relay = FakeRelayTransport()
            val c1 = NdcCandidate("861004", "Metformin 500 MG", "00093104801", "500 MG", "Oral Tablet")
            relay.ndcResults = listOf(c1)

            assertEquals(
                NdcLookupOutcome.Offline,
                RelayNdcLookup(relay, tokenProvider = { null }, online = { true }).lookup(listOf("00093104801")),
            )
            assertEquals(
                NdcLookupOutcome.Offline,
                RelayNdcLookup(relay, tokenProvider = { "tok" }, online = { false }).lookup(listOf("00093104801")),
            )
            assertEquals(
                NdcLookupOutcome.Found(listOf(c1)),
                RelayNdcLookup(relay, tokenProvider = { "tok" }, online = { true }).lookup(listOf("00093104801")),
            )

            relay.failLookupNdc = RelayHttpException(401, "Unauthorized")
            assertEquals(
                NdcLookupOutcome.Offline,
                RelayNdcLookup(relay, tokenProvider = { "tok" }, online = { true }).lookup(listOf("00093104801")),
            )

            relay.failLookupNdc = IOException("network down")
            assertEquals(
                NdcLookupOutcome.Offline,
                RelayNdcLookup(relay, tokenProvider = { "tok" }, online = { true }).lookup(listOf("00093104801")),
            )

            relay.failLookupNdc = RelayHttpException(502, "Upstream failed")
            assertEquals(
                NdcLookupOutcome.Failed("Upstream failed"),
                RelayNdcLookup(relay, tokenProvider = { "tok" }, online = { true }).lookup(listOf("00093104801")),
            )
        }

    @Test
    fun `ScanContent renders multi-candidate picker, lets person pick without guessing, and supports manual fallback`() {
        val c1 = NdcCandidate("1001", "Lisinopril 10 MG", "00093104801", "10 MG", "Oral Tablet")
        val c2 = NdcCandidate("1002", "Lisinopril 20 MG", "00930104801", "20 MG", "Oral Tablet")
        val vm = ScanViewModel(NdcLookupService { NdcLookupOutcome.Found(listOf(c1, c2)) })
        val picked = mutableListOf<NdcCandidate>()

        compose.setContent {
            val state by vm.state.collectAsState()
            TaskRxTheme {
                ScanContent(
                    state = state,
                    onManualNdcChange = vm::setManualNdc,
                    onSubmitManualNdc = { vm.submitManualNdc() },
                    onCameraBarcode = { vm.onCameraBarcodeDetected(it) },
                    onFallbackNameChange = vm::setFallbackName,
                    onConfirmCandidate = { picked += it },
                    onContinueManually = {},
                    onScanAgain = vm::scanAgain,
                    hasCamera = true,
                    initialCameraPermissionGranted = false,
                )
            }
        }

        // Camera permission card shown gracefully alongside manual NDC entry.
        compose.onNodeWithTag("camera_permission_card").assertExists()
        compose.onNodeWithTag("manual_ndc_input").performScrollTo().performTextInput("0093104801")
        compose.onNodeWithTag("manual_ndc_submit_button").performScrollTo().performClick()

        compose.waitUntil(5_000) { vm.state.value.status is ScanStatus.MultipleMatches }
        compose.onNodeWithTag("scan_multiple_matches").performScrollTo().assertExists()
        compose.onNodeWithText("Lisinopril 10 MG").assertExists()
        compose.onNodeWithText("Lisinopril 20 MG").assertExists()
        compose.onNodeWithText("20 MG · Oral Tablet").assertExists()
        compose.onNodeWithTag("ndc_candidate_1002").performScrollTo().performClick()
        assertEquals(listOf(c2), picked)
    }

    @Test
    fun `ScanContent offline fallback shows normalized NDC and passes typed name to continue callback`() {
        val vm = ScanViewModel(OfflineNdcLookup)
        var continuedWith: ScanPrefill? = null

        runBlocking {
            vm.setManualNdc("00093-1048-01")
            vm.submitManualNdc().join()
        }
        vm.setFallbackName("Metformin")

        compose.setContent {
            TaskRxTheme {
                ScanContent(
                    state = vm.state.value,
                    onManualNdcChange = vm::setManualNdc,
                    onSubmitManualNdc = { vm.submitManualNdc() },
                    onCameraBarcode = { vm.onCameraBarcodeDetected(it) },
                    onFallbackNameChange = vm::setFallbackName,
                    onConfirmCandidate = {},
                    onContinueManually = { continuedWith = vm.prefillFromFallback() },
                    onScanAgain = vm::scanAgain,
                    hasCamera = false,
                )
            }
        }

        compose.onNodeWithTag("scan_offline").assertExists()
        compose.onNodeWithText("Normalized NDC: 00093-1048-01").assertExists()
        compose.onNodeWithTag("scan_fallback_continue_button").performScrollTo().performClick()
        assertEquals(ScanPrefill(name = "Metformin", dosage = null, rxcui = null), continuedWith)
    }
}
