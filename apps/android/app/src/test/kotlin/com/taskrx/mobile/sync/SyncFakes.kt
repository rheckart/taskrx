package com.taskrx.mobile.sync

import com.taskrx.mobile.ui.search.DrugMatch
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put

class FakeRelayTransport : RelayTransport {
    val calls = mutableListOf<String>()
    val serverEvents = mutableListOf<JsonObject>()
    var nextSeq = 1L
    var pullLimitOverride: Int? = null
    var mailboxConfig: Pair<String, List<String>>? = null
    var rxnormResults: List<DrugMatch> = emptyList()
    var ndcResults: List<NdcCandidate> = emptyList()
    var ndcHandler: ((List<String>) -> List<NdcCandidate>)? = null
    val rxnormImages = mutableMapOf<String, PillImagePayload>()
    var failStartAuth: Exception? = null
    var failVerifyAuth: Exception? = null
    var failRevokeAuth: Exception? = null
    var failPush: Exception? = null
    var failPull: Exception? = null
    var failMailbox: Exception? = null
    var failSearch: Exception? = null
    var failLookupNdc: Exception? = null
    var failImage: Exception? = null
    var failStream: Exception? = null
    val sseDeltas = Channel<Pair<String, Long?>>(Channel.UNLIMITED)
    var closeSseOnEmpty: Boolean = false

    override suspend fun startAuth(email: String) {
        calls += "startAuth:$email"
        failStartAuth?.let { throw it }
    }

    override suspend fun verifyAuth(email: String, code: String, deviceName: String): VerifyAuthResponse {
        calls += "verifyAuth:$email:$code:$deviceName"
        failVerifyAuth?.let { throw it }
        return VerifyAuthResponse(token = "tok-$email", userId = "user-$email", email = email, deviceId = "dev-1")
    }

    override suspend fun revokeAuth(token: String) {
        calls += "revokeAuth:$token"
        failRevokeAuth?.let { throw it }
    }

    override suspend fun pushEvents(token: String, eventsJsonArray: String): PushEventsResponse {
        calls += "pushEvents"
        failPush?.let { throw it }
        val arr = Json.parseToJsonElement(eventsJsonArray).jsonArray
        val acks =
            buildJsonArray {
                for (elem in arr) {
                    val obj = elem.jsonObject
                    val seq = nextSeq++
                    val stamped =
                        JsonObject(obj + ("serverSeq" to kotlinx.serialization.json.JsonPrimitive(seq)))
                    serverEvents += stamped
                    add(
                        buildJsonObject {
                            put("eventId", obj["eventId"]!!.jsonPrimitive.content)
                            put("serverSeq", seq)
                        },
                    )
                }
            }
        return PushEventsResponse(
            acksJson = acks.toString(),
            ackCount = acks.size,
            latestSeq = nextSeq - 1L,
        )
    }

    override suspend fun pullEvents(token: String, after: Long, limit: Int): PullEventsResponse {
        calls += "pullEvents:$after:$limit"
        failPull?.let { throw it }
        val effectiveLimit = minOf(limit, pullLimitOverride ?: limit)
        val matching =
            serverEvents.filter { (it["serverSeq"]?.jsonPrimitive?.content?.toLongOrNull() ?: 0L) > after }
        val page = matching.take(effectiveLimit)
        val hasMore = matching.size > effectiveLimit
        // Match apps/relay/src/db.rs: latestSeq is the global max sequence for the user, while pageMaxSeq is the page's max.
        val globalLatest =
            serverEvents.maxOfOrNull { it["serverSeq"]!!.jsonPrimitive.content.toLong() } ?: after
        val pageMax = page.maxOfOrNull { it["serverSeq"]!!.jsonPrimitive.content.toLong() }
        return PullEventsResponse(
            eventsJson = JsonArray(page).toString(),
            eventCount = page.size,
            latestSeq = globalLatest,
            hasMore = hasMore,
            pageMaxSeq = pageMax,
        )
    }

    override suspend fun putMailboxConfig(token: String, mailboxPubkey: String, watchedEmails: List<String>) {
        calls += "putMailboxConfig"
        failMailbox?.let { throw it }
        mailboxConfig = mailboxPubkey to watchedEmails
    }

    override suspend fun searchRxnorm(token: String, query: String): List<DrugMatch> {
        calls += "searchRxnorm:$query"
        failSearch?.let { throw it }
        return rxnormResults
    }

    override suspend fun getRxnormByRxcui(token: String, rxcui: String): DrugMatch? {
        calls += "getRxnormByRxcui:$rxcui"
        failSearch?.let { throw it }
        return rxnormResults.firstOrNull { it.rxcui == rxcui }
    }

    override suspend fun getRxnormImage(token: String, rxcui: String): PillImagePayload? {
        calls += "getRxnormImage:$rxcui"
        failImage?.let { throw it }
        return rxnormImages[rxcui]
    }

    override suspend fun lookupNdc(token: String, ndcs: List<String>): List<NdcCandidate> {
        calls += "lookupNdc:${ndcs.joinToString(",")}"
        failLookupNdc?.let { throw it }
        return ndcHandler?.invoke(ndcs) ?: ndcResults
    }

    override suspend fun streamDeltas(
        token: String,
        after: Long,
        onDelta: suspend (wireEventJson: String, seq: Long?) -> Unit,
    ) {
        calls += "streamDeltas:$after"
        failStream?.let { throw it }
        if (closeSseOnEmpty) {
            while (true) {
                val next = sseDeltas.tryReceive().getOrNull() ?: break
                onDelta(next.first, next.second)
            }
            return
        }
        for ((wire, seq) in sseDeltas) {
            onDelta(wire, seq)
        }
    }
}

class FakeConnectivity(initial: Boolean? = true) : Connectivity {
    override val connected: MutableStateFlow<Boolean?> = MutableStateFlow(initial)
    var failCheck: Exception? = null

    override fun isConnected(): Boolean {
        failCheck?.let { throw it }
        return connected.value == true
    }
}
