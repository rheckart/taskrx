package com.taskrx.core.domain

import uniffi.taskrx_core.instanceIdFor as ffiInstanceIdFor

/** Fixed forever. Changing it would give every future mint a different id from the past's. */
const val INSTANCE_ID_NAMESPACE = "937826dc-d56b-41d7-aaef-162b5e2d434f"

/** The id of the Instance for [reminderId]'s Occurrence at [scheduledTime]. */
fun instanceIdFor(reminderId: String, scheduledTime: Long): String =
    ffiInstanceIdFor(reminderId, scheduledTime)
