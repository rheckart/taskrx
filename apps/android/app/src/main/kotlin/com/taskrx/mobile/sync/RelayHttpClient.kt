package com.taskrx.mobile.sync

import com.taskrx.mobile.ui.search.DrugMatch
import java.io.BufferedReader
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.io.InputStream
import java.io.InputStreamReader
import java.net.HttpURLConnection
import java.net.URL
import java.net.URLEncoder
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext
import kotlinx.serialization.Serializable
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.longOrNull
import kotlinx.serialization.json.put

class RelayHttpException(
    val statusCode: Int,
    message: String,
) : IOException(message)

@Serializable
data class VerifyAuthResponse(
    val token: String,
    val userId: String,
    val email: String,
    val deviceId: String,
)

data class PushEventsResponse(
    val acksJson: String,
    val ackCount: Int,
    val latestSeq: Long?,
)

data class PullEventsResponse(
    val eventsJson: String,
    val eventCount: Int,
    val latestSeq: Long,
    val hasMore: Boolean,
    val pageMaxSeq: Long? = null,
)

class PillImagePayload(
    val bytes: ByteArray,
    val contentType: String,
) {
    override fun equals(other: Any?): Boolean {
        if (this === other) return true
        if (other !is PillImagePayload) return false
        return contentType == other.contentType && bytes.contentEquals(other.bytes)
    }

    override fun hashCode(): Int = 31 * bytes.contentHashCode() + contentType.hashCode()
}

data class NdcCandidate(
    val rxcui: String,
    val name: String,
    val ndc: String,
    val strength: String? = null,
    val dosageForm: String? = null,
)

/**
 * Network transport seam for TaskRx Relay HTTP & SSE calls so tests can swap in a deterministic
 * fake alongside real `HttpURLConnection` loopback server tests.
 */
interface RelayTransport {
    suspend fun startAuth(email: String)

    suspend fun verifyAuth(email: String, code: String, deviceName: String): VerifyAuthResponse

    suspend fun revokeAuth(token: String)

    suspend fun pushEvents(token: String, eventsJsonArray: String): PushEventsResponse

    suspend fun pullEvents(token: String, after: Long, limit: Int = DEFAULT_PULL_LIMIT): PullEventsResponse

    suspend fun putMailboxConfig(token: String, mailboxPubkey: String, watchedEmails: List<String>)

    suspend fun searchRxnorm(token: String, query: String): List<DrugMatch>

    suspend fun getRxnormByRxcui(token: String, rxcui: String): DrugMatch?

    suspend fun getRxnormImage(token: String, rxcui: String): PillImagePayload? = null

    suspend fun lookupNdc(token: String, ndcs: List<String>): List<NdcCandidate> = emptyList()

    suspend fun streamDeltas(
        token: String,
        after: Long,
        onDelta: suspend (wireEventJson: String, seq: Long?) -> Unit,
    )

    companion object {
        const val DEFAULT_PULL_LIMIT = 200
    }
}

/**
 * Lightweight [HttpURLConnection] client talking directly to `taskrx-relay`.
 */
class RelayHttpClient(
    baseUrl: String,
    private val connectTimeoutMillis: Int = 5_000,
    private val defaultReadTimeoutMillis: Int = 10_000,
    private val streamReadTimeoutMillis: Int = 60_000,
) : RelayTransport {
    private val base = baseUrl.trimEnd('/')

    override suspend fun startAuth(email: String) {
        val body = buildJsonObject { put("email", email) }.toString()
        requestJson(method = "POST", path = "/v1/auth/start", token = null, body = body)
    }

    override suspend fun verifyAuth(
        email: String,
        code: String,
        deviceName: String,
    ): VerifyAuthResponse {
        val body =
            buildJsonObject {
                put("email", email)
                put("code", code)
                put("deviceName", deviceName)
            }.toString()
        val raw = requestJson(method = "POST", path = "/v1/auth/verify", token = null, body = body)
        return JSON.decodeFromString<VerifyAuthResponse>(raw)
    }

    override suspend fun revokeAuth(token: String) {
        requestJson(method = "POST", path = "/v1/auth/revoke", token = token, body = "{}")
    }

    override suspend fun pushEvents(token: String, eventsJsonArray: String): PushEventsResponse {
        val eventsElem = JSON.parseToJsonElement(eventsJsonArray).jsonArray
        val body = buildJsonObject { put("events", eventsElem) }.toString()
        val raw = requestJson(method = "POST", path = "/v1/events", token = token, body = body)
        val obj = JSON.parseToJsonElement(raw).jsonObject
        val acks = obj["acks"] as? JsonArray ?: JsonArray(emptyList())
        val latestSeq = obj["latestSeq"]?.jsonPrimitive?.longOrNull
        return PushEventsResponse(
            acksJson = acks.toString(),
            ackCount = acks.size,
            latestSeq = latestSeq,
        )
    }

    override suspend fun pullEvents(token: String, after: Long, limit: Int): PullEventsResponse {
        val raw =
            requestJson(
                method = "GET",
                path = "/v1/events?after=$after&limit=$limit",
                token = token,
                body = null,
            )
        val obj = JSON.parseToJsonElement(raw).jsonObject
        val events = obj["events"] as? JsonArray ?: JsonArray(emptyList())
        val latestSeq = obj["latestSeq"]?.jsonPrimitive?.longOrNull ?: after
        val hasMore = obj["hasMore"]?.jsonPrimitive?.booleanOrNull ?: false
        val pageMaxSeq = events.mapNotNull { (it as? JsonObject)?.get("serverSeq")?.jsonPrimitive?.longOrNull }.maxOrNull()
        return PullEventsResponse(
            eventsJson = events.toString(),
            eventCount = events.size,
            latestSeq = latestSeq,
            hasMore = hasMore,
            pageMaxSeq = pageMaxSeq,
        )
    }

    override suspend fun putMailboxConfig(
        token: String,
        mailboxPubkey: String,
        watchedEmails: List<String>,
    ) {
        val body =
            buildJsonObject {
                put("mailboxPubkey", mailboxPubkey)
                put("watchedEmails", buildJsonArray { watchedEmails.forEach { add(JsonPrimitive(it)) } })
            }.toString()
        requestJson(method = "PUT", path = "/v1/mailbox/config", token = token, body = body)
    }

    override suspend fun searchRxnorm(token: String, query: String): List<DrugMatch> {
        val encoded = URLEncoder.encode(query, Charsets.UTF_8.name())
        val raw = requestJson(method = "GET", path = "/v1/rxnorm/search?q=$encoded", token = token, body = null)
        val obj = JSON.parseToJsonElement(raw).jsonObject
        val results = obj["results"] as? JsonArray ?: return emptyList()
        return results.mapNotNull { elem -> parseDrugMatch(elem as? JsonObject) }
    }

    override suspend fun getRxnormByRxcui(token: String, rxcui: String): DrugMatch? {
        val encoded = URLEncoder.encode(rxcui, Charsets.UTF_8.name())
        val raw = requestJson(method = "GET", path = "/v1/rxnorm/rxcui/$encoded", token = token, body = null)
        val obj = JSON.parseToJsonElement(raw).jsonObject
        val resultObj = obj["result"] as? JsonObject ?: return null
        return parseDrugMatch(resultObj)
    }

    override suspend fun lookupNdc(token: String, ndcs: List<String>): List<NdcCandidate> {
        val cleaned = ndcs.map { it.trim() }.filter { it.isNotEmpty() }.distinct().take(3)
        if (cleaned.isEmpty()) return emptyList()
        val encoded = cleaned.joinToString(",") { URLEncoder.encode(it, Charsets.UTF_8.name()) }
        val raw = requestJson(method = "GET", path = "/v1/rxnorm/ndc?ndc=$encoded", token = token, body = null)
        val obj = JSON.parseToJsonElement(raw).jsonObject
        val results = obj["results"] as? JsonArray ?: return emptyList()
        return results.mapNotNull { elem -> parseNdcCandidate(elem as? JsonObject) }
    }

    override suspend fun getRxnormImage(token: String, rxcui: String): PillImagePayload? {
        if (!isValidRxcui(rxcui)) return null
        return withContext(Dispatchers.IO) {
            val conn =
                openConnection(
                    method = "GET",
                    path = "/v1/rxnorm/image?rxcui=$rxcui",
                    token = token,
                    timeoutMillis = defaultReadTimeoutMillis,
                )
            conn.setRequestProperty("Accept", "image/jpeg, image/png, image/webp")
            try {
                val status = conn.responseCode
                if (status == 404) return@withContext null
                if (status !in 200..299) {
                    val errBody = readStream(conn.errorStream ?: conn.inputStream)
                    throw RelayHttpException(status, extractErrorMessage(status, errBody))
                }
                val contentType =
                    conn.contentType
                        ?.substringBefore(';')
                        ?.trim()
                        ?.lowercase()
                        ?: return@withContext null
                if (contentType !in ALLOWED_IMAGE_MIME_TYPES) return@withContext null
                val bytes = readBoundedBytes(conn.inputStream, MAX_IMAGE_BYTES) ?: return@withContext null
                if (bytes.isEmpty()) return@withContext null
                PillImagePayload(bytes = bytes, contentType = contentType)
            } finally {
                conn.disconnect()
            }
        }
    }

    override suspend fun streamDeltas(
        token: String,
        after: Long,
        onDelta: suspend (wireEventJson: String, seq: Long?) -> Unit,
    ) {
        withContext(Dispatchers.IO) {
            val conn = openConnection(method = "GET", path = "/v1/stream?after=$after", token = token, timeoutMillis = streamReadTimeoutMillis)
            conn.setRequestProperty("Accept", "text/event-stream")
            conn.setRequestProperty("Cache-Control", "no-cache")
            val cancelHook = currentCoroutineContext()[Job]?.invokeOnCompletion { conn.disconnect() }
            try {
                val status = conn.responseCode
                if (status !in 200..299) {
                    val errBody = readStream(conn.errorStream ?: conn.inputStream)
                    throw RelayHttpException(status, extractErrorMessage(status, errBody))
                }
                BufferedReader(InputStreamReader(conn.inputStream, Charsets.UTF_8)).use { reader ->
                    var eventType: String? = null
                    var eventId: String? = null
                    val dataBuilder = StringBuilder()

                    suspend fun dispatchIfReady() {
                        if (dataBuilder.isEmpty()) {
                            eventType = null
                            eventId = null
                            return
                        }
                        val type = eventType
                        val data = dataBuilder.toString()
                        val headerSeq = eventId?.toLongOrNull()
                        eventType = null
                        eventId = null
                        dataBuilder.clear()
                        if (type == null || type == "delta") {
                            val (eventJson, envelopeSeq) = unwrapDeltaPayload(data)
                            onDelta(eventJson, headerSeq ?: envelopeSeq)
                        }
                    }

                    while (true) {
                        currentCoroutineContext().ensureActive()
                        val line = reader.readLine() ?: break
                        if (line.isEmpty()) {
                            dispatchIfReady()
                            continue
                        }
                        if (line.startsWith(":")) continue
                        when {
                            line.startsWith("event:") -> eventType = line.removePrefix("event:").trim()
                            line.startsWith("id:") -> eventId = line.removePrefix("id:").trim()
                            line.startsWith("data:") -> {
                                if (dataBuilder.isNotEmpty()) dataBuilder.append('\n')
                                dataBuilder.append(line.removePrefix("data:").removePrefix(" "))
                            }
                        }
                    }
                    dispatchIfReady()
                }
            } finally {
                cancelHook?.dispose()
                conn.disconnect()
            }
        }
    }

    private suspend fun requestJson(
        method: String,
        path: String,
        token: String?,
        body: String?,
    ): String =
        withContext(Dispatchers.IO) {
            val conn = openConnection(method = method, path = path, token = token, timeoutMillis = defaultReadTimeoutMillis)
            conn.setRequestProperty("Accept", "application/json")
            try {
                if (body != null) {
                    conn.doOutput = true
                    conn.setRequestProperty("Content-Type", "application/json")
                    conn.outputStream.use { out -> out.write(body.toByteArray(Charsets.UTF_8)) }
                }
                val status = conn.responseCode
                val payload = readStream(if (status in 200..299) conn.inputStream else (conn.errorStream ?: conn.inputStream))
                if (status !in 200..299) {
                    throw RelayHttpException(status, extractErrorMessage(status, payload))
                }
                payload
            } finally {
                conn.disconnect()
            }
        }

    private fun openConnection(
        method: String,
        path: String,
        token: String?,
        timeoutMillis: Int,
    ): HttpURLConnection {
        val url = URL("$base$path")
        return (url.openConnection() as HttpURLConnection).apply {
            requestMethod = method
            connectTimeout = connectTimeoutMillis
            readTimeout = timeoutMillis
            useCaches = false
            if (!token.isNullOrBlank()) {
                setRequestProperty("Authorization", "Bearer $token")
            }
        }
    }

    private fun readStream(stream: java.io.InputStream?): String =
        stream?.bufferedReader(Charsets.UTF_8)?.use { it.readText() } ?: ""

    private fun readBoundedBytes(stream: InputStream?, maxBytes: Int): ByteArray? {
        stream ?: return null
        return stream.use { input ->
            val out = ByteArrayOutputStream()
            val buf = ByteArray(8192)
            var total = 0
            while (true) {
                val read = input.read(buf)
                if (read < 0) break
                total += read
                if (total > maxBytes) return@use null
                out.write(buf, 0, read)
            }
            out.toByteArray()
        }
    }

    private fun parseDrugMatch(obj: JsonObject?): DrugMatch? {
        obj ?: return null
        val rxcui = obj["rxcui"]?.jsonPrimitive?.contentOrNull?.takeIf { it.isNotBlank() } ?: return null
        val name = obj["name"]?.jsonPrimitive?.contentOrNull?.takeIf { it.isNotBlank() } ?: return null
        return DrugMatch(rxcui = rxcui, name = name)
    }

    private fun parseNdcCandidate(obj: JsonObject?): NdcCandidate? {
        obj ?: return null
        val rxcui = obj["rxcui"]?.jsonPrimitive?.contentOrNull?.takeIf { it.isNotBlank() } ?: return null
        val name = obj["name"]?.jsonPrimitive?.contentOrNull?.takeIf { it.isNotBlank() } ?: return null
        val ndc = obj["ndc"]?.jsonPrimitive?.contentOrNull?.takeIf { it.isNotBlank() } ?: return null
        val strength = obj["strength"]?.jsonPrimitive?.contentOrNull?.takeIf { it.isNotBlank() }
        val dosageForm = obj["dosageForm"]?.jsonPrimitive?.contentOrNull?.takeIf { it.isNotBlank() }
        return NdcCandidate(
            rxcui = rxcui,
            name = name,
            ndc = ndc,
            strength = strength,
            dosageForm = dosageForm,
        )
    }

    private fun unwrapDeltaPayload(raw: String): Pair<String, Long?> {
        val obj = runCatching { JSON.parseToJsonElement(raw) as? JsonObject }.getOrNull() ?: return raw to null
        val nestedEvent = obj["event"] as? JsonObject
        val seq = obj["seq"]?.jsonPrimitive?.longOrNull ?: obj["serverSeq"]?.jsonPrimitive?.longOrNull
        return if (nestedEvent != null && obj["eventId"] == null) {
            nestedEvent.toString() to seq
        } else {
            raw to seq
        }
    }

    private fun extractErrorMessage(status: Int, body: String): String {
        val parsed =
            runCatching { JSON.parseToJsonElement(body).jsonObject }.getOrNull()
        val msg =
            parsed?.get("error")?.jsonPrimitive?.contentOrNull
                ?: parsed?.get("message")?.jsonPrimitive?.contentOrNull
                ?: body.trim().takeIf { it.isNotEmpty() }
        return msg ?: "HTTP $status"
    }

    companion object {
        private val JSON = Json { ignoreUnknownKeys = true }
        internal const val MAX_IMAGE_BYTES = 5 * 1024 * 1024
        private val ALLOWED_IMAGE_MIME_TYPES = setOf("image/jpeg", "image/png", "image/webp")

        fun isValidRxcui(rxcui: String): Boolean =
            rxcui.length in 1..20 && rxcui.all { it in '0'..'9' }
    }
}
