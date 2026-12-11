package com.taskrx.mobile.ui.scan

import com.taskrx.mobile.sync.NdcCandidate
import com.taskrx.mobile.sync.RelayHttpException
import com.taskrx.mobile.sync.RelayTransport
import java.io.IOException
import kotlinx.coroutines.CancellationException

sealed interface NdcLookupOutcome {
    data class Found(val candidates: List<NdcCandidate>) : NdcLookupOutcome

    data object Offline : NdcLookupOutcome

    data class Failed(val message: String) : NdcLookupOutcome
}

fun interface NdcLookupService {
    suspend fun lookup(ndcs: List<String>): NdcLookupOutcome
}

object OfflineNdcLookup : NdcLookupService {
    override suspend fun lookup(ndcs: List<String>): NdcLookupOutcome = NdcLookupOutcome.Offline
}

/**
 * Looks normalized 11-digit NDC candidates up via Relay's `GET /v1/rxnorm/ndc`, distinguishing
 * offline / signed-out states from server errors so the scan screen never guesses and always
 * offers a clean manual fallback.
 */
class RelayNdcLookup(
    private val relay: RelayTransport,
    private val tokenProvider: () -> String?,
    private val online: () -> Boolean,
) : NdcLookupService {
    override suspend fun lookup(ndcs: List<String>): NdcLookupOutcome {
        val token = tokenProvider()
        if (token.isNullOrBlank() || !online()) {
            return NdcLookupOutcome.Offline
        }
        return try {
            NdcLookupOutcome.Found(relay.lookupNdc(token, ndcs))
        } catch (e: CancellationException) {
            throw e
        } catch (e: RelayHttpException) {
            if (e.statusCode == 401) {
                NdcLookupOutcome.Offline
            } else {
                NdcLookupOutcome.Failed(e.message ?: "Lookup failed (HTTP ${e.statusCode})")
            }
        } catch (_: IOException) {
            NdcLookupOutcome.Offline
        } catch (e: Exception) {
            NdcLookupOutcome.Failed(e.message ?: "Lookup failed")
        }
    }
}
