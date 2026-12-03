package com.taskrx.mobile.auth

import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

/** Who is signed in, as far as the app can tell. */
sealed interface AuthStatus {
    /** Session state has not finished starting; nothing can be said yet. */
    data object Loading : AuthStatus

    data object SignedOut : AuthStatus

    /** [userId] is the Relay account id that scopes synced records. */
    data class SignedIn(val userId: String) : AuthStatus
}

sealed interface AuthResult {
    data object Ok : AuthResult

    /** [message] is shown to the person as it stands. */
    data class Failed(val message: String) : AuthResult
}

/**
 * Email-passcode sign-in and sign-up plus E2EE Master Recovery Key management.
 */
interface AuthGateway {
    /**
     * False when this build has no `RELAY_URL` configured: the app runs local-only with no
     * sign-in prompt.
     */
    val configured: Boolean

    val status: StateFlow<AuthStatus>

    suspend fun startSignIn(email: String): AuthResult

    suspend fun completeSignIn(code: String): AuthResult

    suspend fun completeSignIn(code: String, recoveryKey: String?): AuthResult = completeSignIn(code)

    suspend fun startSignUp(email: String): AuthResult

    suspend fun completeSignUp(code: String): AuthResult

    suspend fun completeSignUp(code: String, recoveryKey: String?): AuthResult = completeSignUp(code)

    fun recoveryKey(): String? = null

    suspend fun importRecoveryKey(key: String): AuthResult =
        AuthResult.Failed("Recovery key import is not configured in this build.")

    suspend fun signOut()
}

/** The gateway of a build with no sign-in configured. */
object LocalOnlyAuth : AuthGateway {
    override val configured: Boolean = false
    override val status: StateFlow<AuthStatus> = MutableStateFlow(AuthStatus.SignedOut)

    private val unavailable = AuthResult.Failed("Sign-in is not configured in this build.")

    override suspend fun startSignIn(email: String): AuthResult = unavailable

    override suspend fun completeSignIn(code: String): AuthResult = unavailable

    override suspend fun startSignUp(email: String): AuthResult = unavailable

    override suspend fun completeSignUp(code: String): AuthResult = unavailable

    override suspend fun signOut() = Unit
}
