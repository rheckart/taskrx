package com.taskrx.mobile.sync

import com.taskrx.mobile.ui.search.DrugMatch
import com.taskrx.mobile.ui.search.DrugSearchService
import com.taskrx.mobile.ui.search.OfflineDrugSearch
import kotlinx.coroutines.CancellationException

/**
 * Looks medications up via Relay's `GET /v1/rxnorm/search`, falling back cleanly to
 * [OfflineDrugSearch] when signed out, offline, or when Relay returns an error.
 */
class RelayDrugSearch(
    private val relay: RelayTransport,
    private val tokenProvider: () -> String?,
    private val online: () -> Boolean,
    private val fallback: DrugSearchService = OfflineDrugSearch,
) : DrugSearchService {
    override suspend fun search(query: String): List<DrugMatch> {
        val token = tokenProvider()
        if (token.isNullOrBlank() || !online()) {
            return fallback.search(query)
        }
        return try {
            relay.searchRxnorm(token, query)
        } catch (e: CancellationException) {
            throw e
        } catch (_: Exception) {
            fallback.search(query)
        }
    }
}
