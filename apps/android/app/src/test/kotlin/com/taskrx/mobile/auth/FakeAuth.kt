package com.taskrx.mobile.auth

import com.taskrx.core.events.RecoveryKeys
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

/** An [AuthGateway] the test drives: calls are recorded and a successful code signs the user in. */
class FakeAuth(
    override val configured: Boolean = true,
    initial: AuthStatus = AuthStatus.SignedOut,
    val userId: String = "user_clerk_1",
) : AuthGateway {
    val state = MutableStateFlow(initial)
    override val status: StateFlow<AuthStatus> = state

    val calls = mutableListOf<String>()
    var result: AuthResult = AuthResult.Ok
    var failure: Exception? = null
    var storedRecoveryKey: String? = RecoveryKeys.generate()

    private fun step(name: String, signsIn: Boolean = false): AuthResult {
        calls += name
        failure?.let { throw it }
        if (signsIn && result == AuthResult.Ok) state.value = AuthStatus.SignedIn(userId)
        return result
    }

    override suspend fun startSignIn(email: String) = step("startSignIn:$email")

    override suspend fun completeSignIn(code: String) = step("completeSignIn:$code", signsIn = true)

    override suspend fun completeSignIn(code: String, recoveryKey: String?) =
        step("completeSignIn:$code:${recoveryKey ?: ""}", signsIn = true)

    override suspend fun startSignUp(email: String) = step("startSignUp:$email")

    override suspend fun completeSignUp(code: String) = step("completeSignUp:$code", signsIn = true)

    override suspend fun completeSignUp(code: String, recoveryKey: String?) =
        step("completeSignUp:$code:${recoveryKey ?: ""}", signsIn = true)

    override fun recoveryKey(): String? = storedRecoveryKey

    override suspend fun importRecoveryKey(key: String): AuthResult {
        val trimmed = key.trim()
        calls += "importRecoveryKey:$trimmed"
        if (!RecoveryKeys.isValid(trimmed)) {
            return AuthResult.Failed("Invalid recovery key.")
        }
        storedRecoveryKey = trimmed
        return result
    }

    override suspend fun signOut() {
        calls += "signOut"
        state.value = AuthStatus.SignedOut
    }
}
