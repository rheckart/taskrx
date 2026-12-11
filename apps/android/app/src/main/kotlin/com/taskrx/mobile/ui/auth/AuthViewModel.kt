package com.taskrx.mobile.ui.auth

import androidx.annotation.StringRes
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.taskrx.mobile.R
import com.taskrx.mobile.auth.AuthGateway
import com.taskrx.mobile.auth.AuthResult
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

enum class AuthMode { SignIn, SignUp }

data class AuthState(
    val mode: AuthMode = AuthMode.SignIn,
    val email: String = "",
    val code: String = "",
    val recoveryKey: String = "",
    /** True once a passcode has been requested: the code field and Verify replace Send. */
    val codeSent: Boolean = false,
    val busy: Boolean = false,
    val error: String? = null,
    @StringRes val errorRes: Int? = null,
)

/**
 * The sign-in and sign-up screens' logic: email, then the passcode sent to it (plus an optional
 * Master Recovery Key to link an existing encrypted account).
 */
class AuthViewModel(private val gateway: AuthGateway) : ViewModel() {
    private val _state = MutableStateFlow(AuthState())
    val state: StateFlow<AuthState> = _state.asStateFlow()

    fun setEmail(value: String) = _state.update { it.copy(email = value) }

    fun setCode(value: String) = _state.update { it.copy(code = value) }

    fun setRecoveryKey(value: String) = _state.update { it.copy(recoveryKey = value) }

    /** Switching between the two screens starts that one over. */
    fun switchMode(mode: AuthMode) = _state.update { AuthState(mode = mode, email = it.email) }

    /** Back to the email step, to correct the address or have the code sent again. */
    fun changeEmail() = _state.update { it.copy(codeSent = false, code = "", recoveryKey = "", error = null, errorRes = null) }

    fun sendCode() {
        val current = _state.value
        val email = current.email.trim()
        if (email.isEmpty()) return fail("Please enter your email address.", R.string.auth_error_email_required)
        run {
            when (current.mode) {
                AuthMode.SignIn -> gateway.startSignIn(email)
                AuthMode.SignUp -> gateway.startSignUp(email)
            }
        }
    }

    fun verify() {
        val current = _state.value
        val code = current.code.trim()
        if (code.isEmpty()) {
            return if (current.mode == AuthMode.SignIn) {
                fail("Please enter the passcode.", R.string.auth_error_passcode_required)
            } else {
                fail("Please enter the verification code.", R.string.auth_error_verification_code_required)
            }
        }
        val key = current.recoveryKey.trim().takeIf { it.isNotEmpty() }
        run {
            when (current.mode) {
                AuthMode.SignIn ->
                    if (key == null) gateway.completeSignIn(code) else gateway.completeSignIn(code, key)
                AuthMode.SignUp ->
                    if (key == null) gateway.completeSignUp(code) else gateway.completeSignUp(code, key)
            }
        }
    }

    private fun fail(message: String, @StringRes resId: Int? = null) =
        _state.update { it.copy(error = message, errorRes = resId) }

    /** Runs one gateway step; whether it was the code request or the verification decides what success means. */
    private fun run(step: suspend () -> AuthResult) {
        val sending = !_state.value.codeSent
        _state.update { it.copy(busy = true, error = null, errorRes = null) }
        viewModelScope.launch {
            var fallbackRes: Int? = null
            val result =
                try {
                    step()
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    val msg = e.message
                    if (msg == null) {
                        fallbackRes = R.string.auth_error_generic
                        AuthResult.Failed("Something went wrong. Please try again.")
                    } else {
                        AuthResult.Failed(msg)
                    }
                }
            _state.update {
                when (result) {
                    AuthResult.Ok -> it.copy(busy = false, codeSent = if (sending) true else it.codeSent, error = null, errorRes = null)
                    is AuthResult.Failed -> it.copy(busy = false, error = result.message, errorRes = fallbackRes)
                }
            }
        }
    }
}
