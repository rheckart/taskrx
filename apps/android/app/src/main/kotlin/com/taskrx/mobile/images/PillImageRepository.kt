package com.taskrx.mobile.images

import android.content.Context
import com.taskrx.mobile.sync.RelayHttpClient
import com.taskrx.mobile.sync.RelayTransport
import java.io.File
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/**
 * Wrapper around official manufacturer label image bytes with content-based equality so
 * Compose state flows do not re-emit needlessly on identical payloads.
 */
class LabelImage(val bytes: ByteArray) {
    override fun equals(other: Any?): Boolean =
        this === other || (other is LabelImage && bytes.contentEquals(other.bytes))

    override fun hashCode(): Int = bytes.contentHashCode()
}

/**
 * Local disk cache (`context.cacheDir/pill_images/<rxcui>`) for official manufacturer label
 * images fetched via Relay's authenticated `GET /v1/rxnorm/image?rxcui=...` endpoint.
 *
 * Strictly keyed by official numeric RxCUI only (no loose-pill shape/color classifier).
 * Offline, unauthenticated, 404, or upstream failures degrade silently to `null` so screens
 * simply omit the image rather than showing broken UI.
 */
class PillImageRepository(
    private val cacheDir: File,
    private val relay: RelayTransport?,
    private val tokenProvider: () -> String?,
    private val online: () -> Boolean,
    private val ioDispatcher: CoroutineDispatcher = Dispatchers.IO,
) {
    constructor(
        context: Context,
        relay: RelayTransport?,
        tokenProvider: () -> String?,
        online: () -> Boolean,
        ioDispatcher: CoroutineDispatcher = Dispatchers.IO,
    ) : this(
        cacheDir = File(context.cacheDir, CACHE_DIR_NAME),
        relay = relay,
        tokenProvider = tokenProvider,
        online = online,
        ioDispatcher = ioDispatcher,
    )

    /** Returns the deterministic cache path for a valid numeric [rxcui], or null if invalid. */
    fun cacheFileFor(rxcui: String?): File? {
        val cleaned = rxcui?.trim() ?: return null
        if (!RelayHttpClient.isValidRxcui(cleaned)) return null
        return File(cacheDir, cleaned)
    }

    /**
     * Loads the official manufacturer label image bytes for [rxcui], serving from disk cache
     * first (including while offline) and falling back to an authenticated Relay fetch.
     * Returns `null` cleanly when unavailable, offline, invalid, or on error.
     */
    suspend fun getImageBytes(rxcui: String?): ByteArray? {
        val cleaned = rxcui?.trim() ?: return null
        if (!RelayHttpClient.isValidRxcui(cleaned)) return null
        val target = File(cacheDir, cleaned)

        val cached =
            withContext(ioDispatcher) {
                readCached(target)
            }
        if (cached != null) return cached

        val transport = relay ?: return null
        val token = tokenProvider()?.takeIf { it.isNotBlank() } ?: return null
        if (!online()) return null

        val fetched =
            try {
                transport.getRxnormImage(token, cleaned)
            } catch (e: CancellationException) {
                throw e
            } catch (_: Exception) {
                null
            } ?: return null

        if (fetched.bytes.isEmpty() || fetched.bytes.size > RelayHttpClient.MAX_IMAGE_BYTES) {
            return null
        }

        withContext(ioDispatcher) {
            writeCached(target, fetched.bytes)
        }
        return fetched.bytes
    }

    private fun readCached(file: File): ByteArray? =
        runCatching {
            if (!file.isFile) return@runCatching null
            val len = file.length()
            if (len <= 0L || len > RelayHttpClient.MAX_IMAGE_BYTES.toLong()) return@runCatching null
            file.readBytes()
        }.getOrNull()

    private fun writeCached(target: File, bytes: ByteArray) {
        runCatching {
            cacheDir.mkdirs()
            val tmp = File(cacheDir, "${target.name}.tmp")
            tmp.writeBytes(bytes)
            if (!tmp.renameTo(target)) {
                target.writeBytes(bytes)
                tmp.delete()
            }
        }
    }

    companion object {
        const val CACHE_DIR_NAME = "pill_images"
    }
}
