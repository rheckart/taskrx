package com.taskrx.mobile

import com.taskrx.core.events.EventStore
import com.taskrx.core.events.RecoveryKeys

/**
 * The application Robolectric runs. Uses an in-memory encrypted [EventStore] and local-only auth.
 */
class TestTaskRxApplication : TaskRxApplication() {
    override fun createContainer(): AppContainer =
        AppContainer(this, EventStore.openInMemory(RecoveryKeys.generate(), "test-device"))
}
