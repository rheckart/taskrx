package com.taskrx.mobile.auth

import com.taskrx.core.events.RecoveryKeys
import com.taskrx.mobile.data.MasterKeyStore
import com.taskrx.mobile.data.RelaySession
import com.taskrx.mobile.sync.FakeRelayTransport
import java.io.IOException
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertIs
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlinx.coroutines.runBlocking

class RelayAuthGatewayTest {
    @Test
    fun `sign-in generates recovery key, persists session, and restores SignedIn across restart`() =
        runBlocking {
            val keyStore = MasterKeyStore.inMemory { "dev-a" }
            val transport = FakeRelayTransport()
            val changedKeys = mutableListOf<String>()
            val gateway =
                RelayAuthGateway(
                    transport = transport,
                    keyStore = keyStore,
                    configured = true,
                    onRecoveryKeyChanged = { changedKeys += it },
                )

            assertEquals(AuthStatus.SignedOut, gateway.status.value)
            assertIs<AuthResult.Ok>(gateway.startSignIn("alice@example.com"))
            assertIs<AuthResult.Ok>(gateway.completeSignIn("123456"))

            assertEquals(AuthStatus.SignedIn("user-alice@example.com"), gateway.status.value)
            val savedKey = gateway.recoveryKey()
            assertNotNull(savedKey)
            assertTrue(RecoveryKeys.isValid(savedKey))
            assertEquals(listOf(savedKey), changedKeys)
            assertEquals("tok-alice@example.com", gateway.bearerToken())
            assertEquals(listOf("startAuth:alice@example.com", "verifyAuth:alice@example.com:123456:android"), transport.calls)

            // Reconstructing after app restart restores SignedIn directly from MasterKeyStore.
            val reopened = RelayAuthGateway(transport = transport, keyStore = keyStore, configured = true)
            assertEquals(AuthStatus.SignedIn("user-alice@example.com"), reopened.status.value)
        }

    @Test
    fun `invalid optional recovery key is rejected before verifyAuth consumes the code`() =
        runBlocking {
            val keyStore = MasterKeyStore.inMemory()
            val transport = FakeRelayTransport()
            val gateway = RelayAuthGateway(transport, keyStore)

            assertIs<AuthResult.Ok>(gateway.startSignIn("bob@example.com"))
            val failed = assertIs<AuthResult.Failed>(gateway.completeSignIn("111222", "NOT-A-VALID-KEY"))
            assertTrue(failed.message.contains("Invalid recovery key"))
            assertEquals(listOf("startAuth:bob@example.com"), transport.calls)
            assertEquals(AuthStatus.SignedOut, gateway.status.value)

            val providedKey = RecoveryKeys.generate()
            assertIs<AuthResult.Ok>(gateway.completeSignIn("111222", " $providedKey "))
            assertEquals(providedKey, gateway.recoveryKey())
            assertEquals("verifyAuth:bob@example.com:111222:android", transport.calls.last())
        }

    @Test
    fun `importRecoveryKey validates key and notifies onRecoveryKeyChanged`() =
        runBlocking {
            val keyStore = MasterKeyStore.inMemory()
            val callbacks = mutableListOf<String>()
            val gateway = RelayAuthGateway(FakeRelayTransport(), keyStore, onRecoveryKeyChanged = { callbacks += it })

            assertIs<AuthResult.Failed>(gateway.importRecoveryKey("bad-key"))
            val valid = RecoveryKeys.generate()
            assertIs<AuthResult.Ok>(gateway.importRecoveryKey("  $valid "))
            assertEquals(valid, gateway.recoveryKey())
            assertEquals(listOf(valid), callbacks)
        }

    @Test
    fun `signOut revokes token best-effort and clears session even when offline`() =
        runBlocking {
            val keyStore = MasterKeyStore.inMemory()
            keyStore.saveSession(RelaySession(token = "tok-old", userId = "u1", email = "u1@example.com"))
            val transport = FakeRelayTransport().apply { failRevokeAuth = IOException("offline") }
            val gateway = RelayAuthGateway(transport, keyStore)

            gateway.signOut()

            assertEquals(listOf("revokeAuth:tok-old"), transport.calls)
            assertNull(keyStore.loadSession())
            assertEquals(AuthStatus.SignedOut, gateway.status.value)
        }
}
