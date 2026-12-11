package com.taskrx.mobile.ui.auth

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import com.taskrx.mobile.R
import com.taskrx.mobile.ui.TaskRxColors
import com.taskrx.mobile.ui.components.PrimaryButton

/**
 * Sign in / sign up with an emailed passcode plus an optional E2EE Recovery Key (`TRXK-...`)
 * when linking an existing encrypted account from another device.
 */
@Composable
fun AuthContent(state: AuthState, actions: AuthActions, modifier: Modifier = Modifier) {
    val signIn = state.mode == AuthMode.SignIn
    Column(
        modifier.fillMaxSize().imePadding().verticalScroll(rememberScrollState()).padding(24.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(16.dp, Alignment.CenterVertically),
    ) {
        Text(
            stringResource(if (signIn) R.string.auth_title_sign_in else R.string.auth_title_sign_up),
            style = MaterialTheme.typography.headlineMedium,
            fontWeight = FontWeight.Bold,
        )
        Text(
            stringResource(if (signIn) R.string.auth_subtitle_sign_in else R.string.auth_subtitle_sign_up),
            color = TaskRxColors.Secondary,
            textAlign = TextAlign.Center,
        )

        OutlinedTextField(
            value = state.email,
            onValueChange = actions.onEmail,
            modifier = Modifier.fillMaxWidth(),
            enabled = !state.busy && !state.codeSent,
            singleLine = true,
            label = { Text(stringResource(R.string.auth_field_email)) },
            placeholder = { Text(stringResource(R.string.auth_field_email_placeholder)) },
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Email),
        )

        val errorMessage = state.errorRes?.let { stringResource(it) } ?: state.error
        errorMessage?.let { Text(it, color = TaskRxColors.Error, textAlign = TextAlign.Center) }

        if (state.codeSent) {
            Text(stringResource(R.string.auth_code_prompt), color = TaskRxColors.Secondary, textAlign = TextAlign.Center)
            OutlinedTextField(
                value = state.code,
                onValueChange = { actions.onCode(it.take(CODE_LENGTH)) },
                modifier = Modifier.fillMaxWidth(),
                enabled = !state.busy,
                singleLine = true,
                label = { Text(stringResource(if (signIn) R.string.auth_field_passcode else R.string.auth_field_verification_code)) },
                placeholder = { Text(stringResource(R.string.auth_field_code_placeholder)) },
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.NumberPassword),
            )
            OutlinedTextField(
                value = state.recoveryKey,
                onValueChange = actions.onRecoveryKey,
                modifier = Modifier.fillMaxWidth(),
                enabled = !state.busy,
                singleLine = true,
                label = { Text(stringResource(R.string.auth_field_recovery_key)) },
                placeholder = { Text(stringResource(R.string.auth_field_recovery_key_placeholder)) },
                supportingText = { Text(stringResource(R.string.auth_field_recovery_key_hint)) },
            )
            PrimaryButton(stringResource(R.string.auth_action_verify), actions.onVerify, busy = state.busy)
            TextButton(onClick = actions.onChangeEmail, enabled = !state.busy) { Text(stringResource(R.string.auth_action_change_email)) }
        } else {
            PrimaryButton(
                stringResource(if (signIn) R.string.auth_action_send_passcode else R.string.auth_action_send_code),
                actions.onSend,
                busy = state.busy,
            )
        }

        TextButton(onClick = { actions.onMode(if (signIn) AuthMode.SignUp else AuthMode.SignIn) }, enabled = !state.busy) {
            Text(stringResource(if (signIn) R.string.auth_switch_to_sign_up else R.string.auth_switch_to_sign_in))
        }
    }
}

private const val CODE_LENGTH = 6

data class AuthActions(
    val onEmail: (String) -> Unit,
    val onCode: (String) -> Unit,
    val onSend: () -> Unit,
    val onVerify: () -> Unit,
    val onChangeEmail: () -> Unit,
    val onMode: (AuthMode) -> Unit,
    val onRecoveryKey: (String) -> Unit = {},
)
