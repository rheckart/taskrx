package com.taskrx.mobile.sync

import com.sun.net.httpserver.HttpServer
import com.taskrx.mobile.ui.search.DrugMatch
import java.net.InetAddress
import java.net.InetSocketAddress
import java.util.concurrent.Executors
import kotlin.test.AfterTest
import kotlin.test.BeforeTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertNull
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive

class RelayHttpClientTest {
    private lateinit var server: HttpServer
    private lateinit var client: RelayHttpClient

    private val seenRequests = mutableListOf<Triple<String, String, String?>>()
    private val handlers = LinkedHashMap<String, (method: String, query: String?, authHeader: String?, body: String) -> Pair<Int, String>>()
    private var binaryImageHandler: ((query: String?, authHeader: String?) -> Triple<Int, String, ByteArray>)? = null

    @BeforeTest
    fun setUp() {
        server = HttpServer.create(InetSocketAddress(InetAddress.getLoopbackAddress(), 0), 0)
        server.executor = Executors.newCachedThreadPool()
        server.createContext("/") { ex ->
            val path = ex.requestURI.path
            val query = ex.requestURI.rawQuery
            val method = ex.requestMethod
            val auth = ex.requestHeaders.getFirst("Authorization")
            val body = ex.requestBody.bufferedReader(Charsets.UTF_8).readText()
            seenRequests += Triple("$method $path", query ?: "", auth)

            if (path == "/v1/stream") {
                val payload =
                    buildString {
                        append(": keepalive\n\n")
                        append("event: delta\n")
                        append("id: 7\n")
                        append("""data: {"eventId":"ev-7","hlcWallMs":100,"hlcCounter":0,"deviceId":"d1"}""")
                        append("\n\n")
                        append("event: ping\n")
                        append("data: {}\n\n")
                        append("event: delta\n")
                        append("""data: {"seq":8,"event":{"eventId":"ev-8","hlcWallMs":101,"hlcCounter":0,"deviceId":"d1"}}""")
                        append("\n\n")
                    }.toByteArray(Charsets.UTF_8)
                ex.responseHeaders.add("Content-Type", "text/event-stream")
                ex.sendResponseHeaders(200, payload.size.toLong())
                ex.responseBody.use { it.write(payload) }
                return@createContext
            }

            if (path == "/v1/rxnorm/image") {
                val (code, contentType, bytes) =
                    binaryImageHandler?.invoke(query, auth)
                        ?: Triple(404, "application/json", """{"error":"No official label image found for rxcui"}""".toByteArray(Charsets.UTF_8))
                ex.responseHeaders.add("Content-Type", contentType)
                ex.sendResponseHeaders(code, bytes.size.toLong())
                ex.responseBody.use { it.write(bytes) }
                return@createContext
            }

            val key = "$method $path"
            val (code, respBody) =
                handlers[key]?.invoke(method, query, auth, body)
                    ?: (404 to """{"error":"unexpected $key"}""")
            val bytes = respBody.toByteArray(Charsets.UTF_8)
            ex.responseHeaders.add("Content-Type", "application/json")
            ex.sendResponseHeaders(code, bytes.size.toLong())
            ex.responseBody.use { it.write(bytes) }
        }
        server.start()
        client = RelayHttpClient("http://127.0.0.1:${server.address.port}")
    }

    @AfterTest
    fun tearDown() {
        server.stop(0)
    }

    @Test
    fun `auth start, verify, and revoke follow wire contract`() =
        runBlocking {
            handlers["POST /v1/auth/start"] = { _, _, auth, body ->
                assertNull(auth)
                val obj = Json.parseToJsonElement(body).jsonObject
                assertEquals("me@example.com", obj["email"]!!.jsonPrimitive.content)
                200 to """{"ok":true}"""
            }
            handlers["POST /v1/auth/verify"] = { _, _, auth, body ->
                assertNull(auth)
                val obj = Json.parseToJsonElement(body).jsonObject
                assertEquals("me@example.com", obj["email"]!!.jsonPrimitive.content)
                assertEquals("123456", obj["code"]!!.jsonPrimitive.content)
                assertEquals("android", obj["deviceName"]!!.jsonPrimitive.content)
                200 to """{"token":"tok-1","userId":"usr-1","email":"me@example.com","deviceId":"dev-1"}"""
            }
            handlers["POST /v1/auth/revoke"] = { _, _, auth, _ ->
                assertEquals("Bearer tok-1", auth)
                200 to """{"ok":true}"""
            }

            client.startAuth("me@example.com")
            val verified = client.verifyAuth("me@example.com", "123456", "android")
            assertEquals(VerifyAuthResponse("tok-1", "usr-1", "me@example.com", "dev-1"), verified)
            client.revokeAuth("tok-1")
        }

    @Test
    fun `pushEvents, pullEvents, putMailboxConfig, and rxnorm decode responses and forward bearer token`() =
        runBlocking {
            handlers["POST /v1/events"] = { _, _, auth, body ->
                assertEquals("Bearer tok-9", auth)
                val obj = Json.parseToJsonElement(body).jsonObject
                assertEquals(1, obj["events"]!!.jsonArray.size)
                200 to """{"acks":[{"eventId":"e1","serverSeq":4}],"latestSeq":4}"""
            }
            handlers["GET /v1/events"] = { _, query, auth, _ ->
                assertEquals("Bearer tok-9", auth)
                assertEquals("after=4&limit=50", query)
                200 to """{"events":[{"eventId":"e2","serverSeq":5}],"latestSeq":12,"hasMore":true}"""
            }
            handlers["PUT /v1/mailbox/config"] = { _, _, auth, body ->
                assertEquals("Bearer tok-9", auth)
                val obj = Json.parseToJsonElement(body).jsonObject
                assertEquals("pub-b64", obj["mailboxPubkey"]!!.jsonPrimitive.content)
                assertEquals(listOf("rx@example.com"), obj["watchedEmails"]!!.jsonArray.map { it.jsonPrimitive.content })
                200 to """{"ok":true}"""
            }
            handlers["GET /v1/rxnorm/search"] = { _, query, auth, _ ->
                assertEquals("Bearer tok-9", auth)
                assertEquals("q=blue+pill", query)
                200 to """{"results":[{"rxcui":"123","name":"Blue Pill 10mg"}]}"""
            }
            handlers["GET /v1/rxnorm/rxcui/123"] = { _, _, auth, _ ->
                assertEquals("Bearer tok-9", auth)
                200 to """{"result":{"rxcui":"123","name":"Blue Pill 10mg"}}"""
            }

            val pushed = client.pushEvents("tok-9", """[{"eventId":"e1"}]""")
            assertEquals(1, pushed.ackCount)
            assertEquals(4L, pushed.latestSeq)

            val pulled = client.pullEvents("tok-9", after = 4L, limit = 50)
            assertEquals(1, pulled.eventCount)
            assertEquals(12L, pulled.latestSeq)
            assertEquals(5L, pulled.pageMaxSeq)
            assertEquals(true, pulled.hasMore)

            client.putMailboxConfig("tok-9", "pub-b64", listOf("rx@example.com"))
            assertEquals(listOf(DrugMatch("123", "Blue Pill 10mg")), client.searchRxnorm("tok-9", "blue pill"))
            assertEquals(DrugMatch("123", "Blue Pill 10mg"), client.getRxnormByRxcui("tok-9", "123"))
        }

    @Test
    fun `streamDeltas skips comments and ping events and delivers raw or wrapped deltas`() =
        runBlocking {
            val deltas = mutableListOf<Pair<String, Long?>>()
            client.streamDeltas("tok-sse", after = 6L) { json, seq ->
                deltas += json to seq
            }

            assertEquals(2, deltas.size)
            assertEquals(7L, deltas[0].second)
            assertEquals("ev-7", Json.parseToJsonElement(deltas[0].first).jsonObject["eventId"]!!.jsonPrimitive.content)
            assertEquals(8L, deltas[1].second)
            assertEquals("ev-8", Json.parseToJsonElement(deltas[1].first).jsonObject["eventId"]!!.jsonPrimitive.content)
            assertEquals("after=6", seenRequests.single().second)
            assertEquals("Bearer tok-sse", seenRequests.single().third)
        }

    @Test
    fun `non-2xx HTTP response surfaces RelayHttpException with error payload message`() =
        runBlocking {
            handlers["POST /v1/auth/verify"] = { _, _, _, _ ->
                401 to """{"error":"Code expired"}"""
            }
            val ex =
                assertFailsWith<RelayHttpException> {
                    client.verifyAuth("me@example.com", "000000", "android")
                }
            assertEquals(401, ex.statusCode)
            assertEquals("Code expired", ex.message)
        }

    @Test
    fun `getRxnormImage fetches authenticated image bytes, handles 404 and bad MIME, and rejects invalid rxcui`() =
        runBlocking {
            val pngBytes = byteArrayOf(0x89.toByte(), 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A)
            binaryImageHandler = { query, auth ->
                assertEquals("Bearer tok-img", auth)
                when (query) {
                    "rxcui=6809" -> Triple(200, "image/png; charset=binary", pngBytes)
                    "rxcui=9999" -> Triple(404, "application/json", """{"error":"No official label image found for rxcui"}""".toByteArray())
                    "rxcui=7777" -> Triple(200, "text/html", "<html>not an image</html>".toByteArray())
                    else -> Triple(502, "application/json", """{"error":"Upstream unavailable"}""".toByteArray())
                }
            }

            val ok = client.getRxnormImage("tok-img", "6809")
            assertEquals(PillImagePayload(pngBytes, "image/png"), ok)

            assertNull(client.getRxnormImage("tok-img", "9999"))
            assertNull(client.getRxnormImage("tok-img", "7777"))

            val countBeforeInvalid = seenRequests.size
            assertNull(client.getRxnormImage("tok-img", "../etc/passwd"))
            assertNull(client.getRxnormImage("tok-img", ""))
            assertEquals(countBeforeInvalid, seenRequests.size, "invalid rxcui must not hit the network")

            val err =
                assertFailsWith<RelayHttpException> {
                    client.getRxnormImage("tok-img", "5020")
                }
            assertEquals(502, err.statusCode)
        }

    @Test
    fun `lookupNdc queries up to 3 comma-separated NDCs with bearer auth and decodes optional strength and dosageForm`() =
        runBlocking {
            handlers["GET /v1/rxnorm/ndc"] = { _, query, auth, _ ->
                assertEquals("Bearer tok-ndc", auth)
                assertEquals("ndc=00093104801,00931048001,00931048010", query)
                200 to
                    """
                    {
                      "results": [
                        {
                          "rxcui": "861004",
                          "name": "metformin hydrochloride 500 MG Oral Tablet",
                          "ndc": "00093104801",
                          "strength": "500 MG",
                          "dosageForm": "Oral Tablet"
                        },
                        {
                          "rxcui": "861007",
                          "name": "metformin hydrochloride 850 MG Oral Tablet",
                          "ndc": "00931048001"
                        }
                      ]
                    }
                    """.trimIndent()
            }

            val candidates =
                client.lookupNdc(
                    "tok-ndc",
                    listOf("00093104801", "00931048001", "00931048010", "99999999999"),
                )
            assertEquals(
                listOf(
                    NdcCandidate(
                        rxcui = "861004",
                        name = "metformin hydrochloride 500 MG Oral Tablet",
                        ndc = "00093104801",
                        strength = "500 MG",
                        dosageForm = "Oral Tablet",
                    ),
                    NdcCandidate(
                        rxcui = "861007",
                        name = "metformin hydrochloride 850 MG Oral Tablet",
                        ndc = "00931048001",
                        strength = null,
                        dosageForm = null,
                    ),
                ),
                candidates,
            )

            val countBeforeEmpty = seenRequests.size
            assertEquals(emptyList(), client.lookupNdc("tok-ndc", listOf(" ", "")))
            assertEquals(countBeforeEmpty, seenRequests.size, "empty NDC list must not hit the network")
        }

    @Test
    fun `lookupNdc surfaces RelayHttpException on 400 or 401`() =
        runBlocking {
            handlers["GET /v1/rxnorm/ndc"] = { _, _, _, _ ->
                401 to """{"error":"Unauthorized"}"""
            }
            val ex =
                assertFailsWith<RelayHttpException> {
                    client.lookupNdc("bad-tok", listOf("00093104801"))
                }
            assertEquals(401, ex.statusCode)
            assertEquals("Unauthorized", ex.message)
        }
}
