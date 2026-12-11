package com.taskrx.mobile.ui.add

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.speech.RecognizerIntent

/**
 * Helpers for speech-to-text reminder intake via the platform's speech recognizer activity.
 *
 * Kept thin and deterministic: the returned transcript goes straight into `:core`'s
 * `ReminderParser` (`readPhrase`), where the person always reviews and confirms the draft.
 */
object VoiceIntake {
    fun buildRecognizerIntent(prompt: String = "Say a medication or task"): Intent =
        Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH).apply {
            putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)
            putExtra(RecognizerIntent.EXTRA_PROMPT, prompt)
            putExtra(RecognizerIntent.EXTRA_MAX_RESULTS, 1)
        }

    fun isAvailable(
        context: Context,
        intent: Intent = buildRecognizerIntent(),
    ): Boolean = intent.resolveActivity(context.packageManager) != null

    /**
     * Extracts the top non-blank transcript from an `ACTION_RECOGNIZE_SPEECH` result, or null
     * when the activity was cancelled or returned no usable speech.
     */
    fun extractTranscript(resultCode: Int, data: Intent?): String? {
        if (resultCode != Activity.RESULT_OK || data == null) return null
        return data
            .getStringArrayListExtra(RecognizerIntent.EXTRA_RESULTS)
            ?.firstOrNull { it.isNotBlank() }
            ?.trim()
    }
}
