package com.taskrx.core.parser

import uniffi.taskrx_core.jsTrim as ffiJsTrim

/** Default gap in minutes for an "as needed" medication when none is named. */
const val DEFAULT_AS_NEEDED_GAP_MINUTES: Int = 4 * 60

/** JS `String.prototype.trim`, delegated to `taskrx_core`. */
fun jsTrim(value: String): String = ffiJsTrim(value)
