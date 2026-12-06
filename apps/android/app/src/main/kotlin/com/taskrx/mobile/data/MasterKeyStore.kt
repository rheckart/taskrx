package com.taskrx.mobile.data

import android.content.Context
import android.content.SharedPreferences
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import com.taskrx.core.events.RecoveryKeys
import java.security.GeneralSecurityException
import java.security.KeyStore
import java.security.ProviderException
import java.util.Base64
import java.util.UUID
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import kotlinx.serialization.Serializable
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json

/**
 * Signed-in Relay session held on this device.
 */
@Serializable
data class RelaySession(
    val token: String,
    val userId: String,
    val email: String,
)

/**
 * Low-level key/value persistence used by [MasterKeyStore].
 */
interface SecretBacking {
    fun getPlain(key: String): String?

    fun putPlain(key: String, value: String?)

    fun getSecret(key: String): String?

    fun putSecret(key: String, value: String?)
}

/**
 * Persists the per-device UUID `deviceId`, the E2EE Master Recovery Key (`TRXK-...`), and the
 * Relay bearer session `{ token, userId, email }`.
 *
 * On Android devices with Keystore support (minSdk 33+), secrets are sealed with a non-exportable
 * AES-256-GCM key in `AndroidKeyStore`. In JVM / Robolectric unit tests where `AndroidKeyStore`
 * is absent, persistence falls back cleanly to SharedPreferences / in-memory storage.
 */
class MasterKeyStore(
    private val backing: SecretBacking,
    private val newDeviceId: () -> String = { UUID.randomUUID().toString() },
) {
    constructor(context: Context) : this(SharedPrefsSecretBacking(context))

    private val lock = Any()

    fun deviceId(): String =
        synchronized(lock) {
            backing.getPlain(KEY_DEVICE_ID)?.takeIf { it.isNotBlank() } ?: run {
                val created = newDeviceId()
                backing.putPlain(KEY_DEVICE_ID, created)
                created
            }
        }

    fun recoveryKey(): String? =
        synchronized(lock) {
            backing.getSecret(KEY_RECOVERY_KEY)?.takeIf { it.isNotBlank() }
        }

    fun getOrCreateRecoveryKey(): String =
        synchronized(lock) {
            recoveryKey()?.takeIf(RecoveryKeys::isValid) ?: run {
                val generated = RecoveryKeys.generate()
                backing.putSecret(KEY_RECOVERY_KEY, generated)
                generated
            }
        }

    fun importRecoveryKey(rawKey: String): String =
        synchronized(lock) {
            val trimmed = rawKey.trim()
            require(RecoveryKeys.isValid(trimmed)) { "Invalid recovery key." }
            backing.putSecret(KEY_RECOVERY_KEY, trimmed)
            trimmed
        }

    fun loadSession(): RelaySession? =
        synchronized(lock) {
            val raw = backing.getSecret(KEY_SESSION) ?: return null
            runCatching { JSON.decodeFromString<RelaySession>(raw) }.getOrNull()
        }

    fun saveSession(session: RelaySession) {
        synchronized(lock) {
            backing.putSecret(KEY_SESSION, JSON.encodeToString(session))
        }
    }

    fun clearSession() {
        synchronized(lock) {
            backing.putSecret(KEY_SESSION, null)
        }
    }

    companion object {
        private const val PREFS_NAME = "taskrx_master_keystore"
        private const val KEY_DEVICE_ID = "device_id"
        private const val KEY_RECOVERY_KEY = "recovery_key"
        private const val KEY_SESSION = "relay_session"
        private val JSON = Json { ignoreUnknownKeys = true }

        /** Pure in-memory store for non-Android unit tests. */
        fun inMemory(newDeviceId: () -> String = { UUID.randomUUID().toString() }): MasterKeyStore =
            MasterKeyStore(InMemorySecretBacking(), newDeviceId)
    }
}

private class InMemorySecretBacking : SecretBacking {
    private val map = LinkedHashMap<String, String>()

    override fun getPlain(key: String): String? = map[key]

    override fun putPlain(key: String, value: String?) {
        if (value == null) map.remove(key) else map[key] = value
    }

    override fun getSecret(key: String): String? = map["secret:$key"]

    override fun putSecret(key: String, value: String?) {
        if (value == null) map.remove("secret:$key") else map["secret:$key"] = value
    }
}

internal interface AesGcmKeyProvider {
    fun getOrCreateKey(): SecretKey?
}

internal object AndroidKeystoreKeyProvider : AesGcmKeyProvider {
    private const val ANDROID_KEYSTORE = "AndroidKeyStore"
    private const val KEY_ALIAS = "taskrx_master_keystore_v1"

    override fun getOrCreateKey(): SecretKey? =
        try {
            val keyStore = KeyStore.getInstance(ANDROID_KEYSTORE).apply { load(null) }
            val existing = keyStore.getKey(KEY_ALIAS, null) as? SecretKey
            if (existing != null) {
                existing
            } else {
                val keyGenerator =
                    KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, ANDROID_KEYSTORE)
                keyGenerator.init(
                    KeyGenParameterSpec.Builder(
                        KEY_ALIAS,
                        KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
                    )
                        .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                        .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                        .setKeySize(256)
                        .build(),
                )
                keyGenerator.generateKey()
            }
        } catch (_: GeneralSecurityException) {
            null
        } catch (_: ProviderException) {
            null
        }
}

internal class SharedPrefsSecretBacking(
    private val prefs: SharedPreferences,
    private val keyProvider: AesGcmKeyProvider = AndroidKeystoreKeyProvider,
) : SecretBacking {
    constructor(context: Context) : this(
        context.applicationContext.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE),
    )

    override fun getPlain(key: String): String? = prefs.getString(key, null)

    override fun putPlain(key: String, value: String?) {
        prefs.edit().apply {
            if (value == null) remove(key) else putString(key, value)
        }.apply()
    }

    override fun getSecret(key: String): String? {
        val stored = prefs.getString(SECRET_PREFIX + key, null) ?: return null
        return when {
            stored.startsWith(PREFIX_GCM) -> decryptGcm(stored.removePrefix(PREFIX_GCM))
            stored.startsWith(PREFIX_RAW) ->
                runCatching {
                    String(Base64.getDecoder().decode(stored.removePrefix(PREFIX_RAW)), Charsets.UTF_8)
                }.getOrNull()
            else -> stored
        }
    }

    override fun putSecret(key: String, value: String?) {
        val prefKey = SECRET_PREFIX + key
        if (value == null) {
            prefs.edit().remove(prefKey).apply()
            return
        }
        val encoded = encryptGcm(value) ?: (PREFIX_RAW + Base64.getEncoder().encodeToString(value.toByteArray(Charsets.UTF_8)))
        prefs.edit().putString(prefKey, encoded).apply()
    }

    private fun encryptGcm(plaintext: String): String? {
        val key = keyProvider.getOrCreateKey() ?: return null
        return try {
            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(Cipher.ENCRYPT_MODE, key)
            val iv = cipher.iv
            val encrypted = cipher.doFinal(plaintext.toByteArray(Charsets.UTF_8))
            val combined = ByteArray(iv.size + encrypted.size)
            System.arraycopy(iv, 0, combined, 0, iv.size)
            System.arraycopy(encrypted, 0, combined, iv.size, encrypted.size)
            PREFIX_GCM + Base64.getEncoder().encodeToString(combined)
        } catch (_: GeneralSecurityException) {
            null
        } catch (_: ProviderException) {
            null
        }
    }

    private fun decryptGcm(payloadBase64: String): String? {
        val key = keyProvider.getOrCreateKey() ?: return null
        return try {
            val combined = Base64.getDecoder().decode(payloadBase64)
            if (combined.size <= GCM_IV_BYTES) return null
            val iv = combined.copyOfRange(0, GCM_IV_BYTES)
            val ciphertext = combined.copyOfRange(GCM_IV_BYTES, combined.size)
            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(GCM_TAG_BITS, iv))
            String(cipher.doFinal(ciphertext), Charsets.UTF_8)
        } catch (_: IllegalArgumentException) {
            null
        } catch (_: GeneralSecurityException) {
            null
        } catch (_: ProviderException) {
            null
        }
    }

    companion object {
        private const val PREFS_NAME = "taskrx_master_keystore"
        private const val SECRET_PREFIX = "secret_"
        private const val PREFIX_GCM = "gcm:"
        private const val PREFIX_RAW = "raw:"
        private const val TRANSFORMATION = "AES/GCM/NoPadding"
        private const val GCM_IV_BYTES = 12
        private const val GCM_TAG_BITS = 128
    }
}
