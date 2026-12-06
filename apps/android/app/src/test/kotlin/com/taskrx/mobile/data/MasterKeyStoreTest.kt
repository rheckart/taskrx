package com.taskrx.mobile.data

import android.content.Context
import androidx.test.core.app.ApplicationProvider
import com.taskrx.core.events.RecoveryKeys
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertNotEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

@RunWith(RobolectricTestRunner::class)
class MasterKeyStoreTest {
    private val context: Context get() = ApplicationProvider.getApplicationContext()

    @Test
    fun `deviceId generates once and persists across reads`() {
        var calls = 0
        val store = MasterKeyStore.inMemory { "device-${++calls}" }

        assertEquals("device-1", store.deviceId())
        assertEquals("device-1", store.deviceId())
        assertEquals(1, calls)
    }

    @Test
    fun `getOrCreateRecoveryKey generates a valid TRXK key and importRecoveryKey validates`() {
        val store = MasterKeyStore.inMemory()
        assertNull(store.recoveryKey())

        val generated = store.getOrCreateRecoveryKey()
        assertTrue(RecoveryKeys.isValid(generated))
        assertEquals(generated, store.getOrCreateRecoveryKey())

        val alternate = RecoveryKeys.generate()
        assertNotEquals(generated, alternate)
        assertEquals(alternate, store.importRecoveryKey("  $alternate  "))
        assertEquals(alternate, store.recoveryKey())

        assertFailsWith<IllegalArgumentException> {
            store.importRecoveryKey("TRXK-NOT-VALID")
        }
        assertEquals(alternate, store.recoveryKey())
    }

    @Test
    fun `session save, load, and clear round-trip cleanly`() {
        val store = MasterKeyStore.inMemory()
        assertNull(store.loadSession())

        val session = RelaySession(token = "bearer-tok", userId = "usr-1", email = "pat@example.com")
        store.saveSession(session)
        assertEquals(session, store.loadSession())

        store.clearSession()
        assertNull(store.loadSession())
    }

    @Test
    fun `Robolectric context MasterKeyStore persists secrets cleanly via SharedPreferences fallback`() {
        val prefsName = "test_keystore_fallback_${System.nanoTime()}"
        val prefs = context.getSharedPreferences(prefsName, Context.MODE_PRIVATE)
        val noKeystore =
            object : AesGcmKeyProvider {
                override fun getOrCreateKey(): SecretKey? = null
            }

        val first = MasterKeyStore(SharedPrefsSecretBacking(prefs, noKeystore)) { "dev-robo" }
        assertEquals("dev-robo", first.deviceId())
        val key = first.getOrCreateRecoveryKey()
        val session = RelaySession(token = "t1", userId = "u1", email = "u1@example.com")
        first.saveSession(session)

        val second = MasterKeyStore(SharedPrefsSecretBacking(prefs, noKeystore))
        assertEquals("dev-robo", second.deviceId())
        assertEquals(key, second.recoveryKey())
        assertEquals(session, second.loadSession())
        assertTrue(prefs.getString("secret_recovery_key", "")!!.startsWith("raw:"))
    }

    @Test
    fun `SharedPrefsSecretBacking seals and opens secrets with AES-256-GCM when a SecretKey is provided`() {
        val prefs = context.getSharedPreferences("test_keystore_gcm_${System.nanoTime()}", Context.MODE_PRIVATE)
        val aesKey =
            KeyGenerator.getInstance("AES").apply {
                init(256)
            }.generateKey()
        val provider =
            object : AesGcmKeyProvider {
                override fun getOrCreateKey(): SecretKey = aesKey
            }

        val writer = MasterKeyStore(SharedPrefsSecretBacking(prefs, provider)) { "dev-gcm" }
        val key = writer.getOrCreateRecoveryKey()
        val session = RelaySession(token = "sealed-tok", userId = "u-gcm", email = "gcm@example.com")
        writer.saveSession(session)

        val storedSecret = prefs.getString("secret_recovery_key", "")!!
        assertTrue(storedSecret.startsWith("gcm:"))
        assertNotNull(storedSecret)
        assertTrue(!storedSecret.contains(key))

        val reader = MasterKeyStore(SharedPrefsSecretBacking(prefs, provider))
        assertEquals(key, reader.recoveryKey())
        assertEquals(session, reader.loadSession())
    }
}
