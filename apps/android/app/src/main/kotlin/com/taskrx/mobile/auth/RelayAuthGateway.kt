package com.taskrx.mobile.auth

import com.taskrx.core.events.RecoveryKeys
import com.taskrx.mobile.data.MasterKeyStore
import com.taskrx.mobile.data.RelaySession
import com.taskrx.mobile.sync.RelayTransport
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

/**
 * Passwordless email OTP + E2EE Master Recovery Key [AuthGateway] talking to `taskrx-relay`.
 */
class RelayAuthGateway(
    private val transport: RelayTransport,
    private val keyStore: MasterKeyStore,
    override val configured: Boolean = true,
    private val deviceName: String = "android",
    private val onRecoveryKeyChanged: suspend (String) -> Unit = {},
) : AuthGateway {
    private val mutex = Mutex()
    private val mutableStatus =
        MutableStateFlow<AuthStatus>(
            if (!configured) {
                AuthStatus.SignedOut
            } else {
                keyStore.loadSession()?.let { AuthStatus.SignedIn(it.userId) } ?: AuthStatus.SignedOut
            },
        )
    override val status: StateFlow<AuthStatus> = mutableStatus

    private var pendingEmail: String? = null

    fun bearerToken(): String? = if (configured) keyStore.loadSession()?.token else null

    fun signedInEmail(): String? = if (configured) keyStore.loadSession()?.email else null

    override fun recoveryKey(): String? = keyStore.recoveryKey()

    override suspend fun startSignIn(email: String): AuthResult = startFlow(email)

    override suspend fun completeSignIn(code: String): AuthResult = completeFlow(code, recoveryKey = null)

    override suspend fun completeSignIn(code: String, recoveryKey: String?): AuthResult =
        completeFlow(code, recoveryKey)

    override suspend fun startSignUp(email: String): AuthResult = startFlow(email)

    override suspend fun completeSignUp(code: String): AuthResult = completeFlow(code, recoveryKey = null)

    override suspend fun completeSignUp(code: String, recoveryKey: String?): AuthResult =
        completeFlow(code, recoveryKey)

    override suspend fun importRecoveryKey(key: String): AuthResult =
        mutex.withLock {
            val trimmed = key.trim()
            if (!RecoveryKeys.isValid(trimmed)) {
                return@withLock AuthResult.Failed("Invalid recovery key. Check the format (TRXK-...).")
            }
            val imported = keyStore.importRecoveryKey(trimmed)
            onRecoveryKeyChanged(imported)
            AuthResult.Ok
        }

    override suspend fun signOut() {
        mutex.withLock {
            val token = keyStore.loadSession()?.token
            if (configured && !token.isNullOrBlank()) {
                runCatching { transport.revokeAuth(token) }
            }
            keyStore.clearSession()
            pendingEmail = null
            mutableStatus.value = AuthStatus.SignedOut
        }
    }

    private suspend fun startFlow(email: String): AuthResult =
        mutex.withLock {
            if (!configured) return@withLock AuthResult.Failed("Sync is not configured in this build.")
            val trimmed = email.trim()
            if (trimmed.isEmpty()) return@withLock AuthResult.Failed("Enter your email address.")
            return@withLock try {
                transport.startAuth(trimmed)
                pendingEmail = trimmed
                AuthResult.Ok
            } catch (e: Exception) {
                AuthResult.Failed(e.message ?: "Could not start sign-in.")
            }
        }

    private suspend fun completeFlow(code: String, recoveryKey: String?): AuthResult =
        mutex.withLock {
            if (!configured) return@withLock AuthResult.Failed("Sync is not configured in this build.")
            val email = pendingEmail ?: return@withLock AuthResult.Failed("Enter your email address first.")
            val trimmedCode = code.trim()
            if (trimmedCode.isEmpty()) return@withLock AuthResult.Failed("Enter the verification code.")

            // Validate recovery key before verifying the OTP so a typo does not consume a code.
            val providedKey = recoveryKey?.trim()?.takeIf { it.isNotEmpty() }
            if (providedKey != null && !RecoveryKeys.isValid(providedKey)) {
                return@withLock AuthResult.Failed("Invalid recovery key. Check the format (TRXK-...).")
            }

            return@withLock try {
                val verified = transport.verifyAuth(email, trimmedCode, deviceName)
                val activeKey =
                    if (providedKey != null) {
                        keyStore.importRecoveryKey(providedKey)
                    } else {
                        keyStore.getOrCreateRecoveryKey()
                    }
                keyStore.saveSession(
                    RelaySession(
                        token = verified.token,
                        userId = verified.userId,
                        email = verified.email,
                    ),
                )
                onRecoveryKeyChanged(activeKey)
                pendingEmail = null
                mutableStatus.value = AuthStatus.SignedIn(verified.userId)
                AuthResult.Ok
            } catch (e: Exception) {
                AuthResult.Failed(e.message ?: "Verification failed.")
            }
        }
}
