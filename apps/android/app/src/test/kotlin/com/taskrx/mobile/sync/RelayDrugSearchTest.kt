package com.taskrx.mobile.sync

import com.taskrx.mobile.ui.search.DrugMatch
import com.taskrx.mobile.ui.search.DrugSearchUnavailable
import java.io.IOException
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlinx.coroutines.runBlocking

class RelayDrugSearchTest {
    @Test
    fun `returns relay matches when signed in and online`() =
        runBlocking<Unit> {
            val relay =
                FakeRelayTransport().apply {
                    rxnormResults = listOf(DrugMatch("83367", "Atorvastatin 20 MG Oral Tablet"))
                }
            val service =
                RelayDrugSearch(
                    relay = relay,
                    tokenProvider = { "tok-1" },
                    online = { true },
                )

            val results = service.search("atorvastatin")

            assertEquals(listOf(DrugMatch("83367", "Atorvastatin 20 MG Oral Tablet")), results)
            assertEquals(listOf("searchRxnorm:atorvastatin"), relay.calls)
        }

    @Test
    fun `falls back to OfflineDrugSearch when signed out, offline, or relay fails`() =
        runBlocking<Unit> {
            val relay = FakeRelayTransport()
            var token: String? = null
            var online = true
            val service = RelayDrugSearch(relay, { token }, { online })

            assertFailsWith<DrugSearchUnavailable> { service.search("aspirin") }

            token = "tok-1"
            online = false
            assertFailsWith<DrugSearchUnavailable> { service.search("aspirin") }

            online = true
            relay.failSearch = IOException("timeout")
            assertFailsWith<DrugSearchUnavailable> { service.search("aspirin") }
        }
}
