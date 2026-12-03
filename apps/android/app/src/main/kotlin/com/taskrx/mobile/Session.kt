package com.taskrx.mobile

import android.util.Log
import com.taskrx.mobile.auth.AuthGateway
import com.taskrx.mobile.auth.AuthStatus
import com.taskrx.mobile.auth.LocalOnlyAuth
import com.taskrx.mobile.notifications.CurrentUser
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

/**
 * Whose data this device is showing.
 *
 * Signed in, it is the Relay account `userId` that scopes synced records. Signed out (or in a
 * build with no `RELAY_URL` configured) the app runs local-only as [LOCAL_USER_ID].
 */
class Session(
    private val current: CurrentUser,
    private val auth: AuthGateway = LocalOnlyAuth,
    /** Moves what the local user wrote to the account signing in ([com.taskrx.mobile.data.LocalAdoption]). */
    private val adoptLocal: suspend (from: String, to: String) -> Unit = { _, _ -> },
    /** Optional hook that also adopts legacy Room userIds captured during migration. */
    private val adoptAllOnSignIn: (suspend (to: String) -> Unit)? = null,
) {
    val userId: String get() = signedInUserId ?: current.get() ?: LOCAL_USER_ID

    val signedInUserId: String? get() = (auth.status.value as? AuthStatus.SignedIn)?.userId

    fun start() {
        if (current.get() == null) current.set(LOCAL_USER_ID)
    }

    fun follow(scope: CoroutineScope, onChange: () -> Unit) {
        scope.launch {
            var wasSignedIn = false
            auth.status.collect { status ->
                when {
                    status is AuthStatus.SignedIn -> {
                        wasSignedIn = true
                        try {
                            if (adoptAllOnSignIn != null) {
                                adoptAllOnSignIn.invoke(status.userId)
                            } else {
                                adoptLocal(LOCAL_USER_ID, status.userId)
                            }
                        } catch (e: CancellationException) {
                            throw e
                        } catch (e: Exception) {
                            Log.e(TAG, "moving signed-out reminders to the account failed", e)
                        }
                        current.set(status.userId)
                        onChange()
                    }
                    status == AuthStatus.SignedOut && wasSignedIn -> {
                        wasSignedIn = false
                        current.set(LOCAL_USER_ID)
                        onChange()
                    }
                }
            }
        }
    }

    companion object {
        private const val TAG = "session"

        /** The only user while signed out or in a local-only build. */
        const val LOCAL_USER_ID: String = "local-user"
    }
}
