package com.taskrx.core.domain

import com.taskrx.core.internal.ffiCall
import com.taskrx.core.internal.parseJsonArray
import com.taskrx.core.internal.toDomain
import com.taskrx.core.internal.toFfi
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import uniffi.taskrx_core.NoticeRule as FfiNoticeRule
import uniffi.taskrx_core.normalizeSourceValue as ffiNormalizeSourceValue
import uniffi.taskrx_core.noticeResolutionFromWire
import uniffi.taskrx_core.noticeRulesFromJson as ffiNoticeRulesFromJson
import uniffi.taskrx_core.noticeRulesToJson as ffiNoticeRulesToJson
import uniffi.taskrx_core.parseNoticeTerms as ffiParseNoticeTerms
import uniffi.taskrx_core.sourceKindFromWire

/** Where a Notice came from. A watched source can only be an email or an app; a share is the person's own act. */
enum class SourceKind(val wire: String) {
    Email("email"),
    App("app"),
    Share("share"),
    ;

    companion object {
        fun fromWire(wire: String): SourceKind? = sourceKindFromWire(wire)?.toDomain()
    }
}

/** What became of a Notice: still waiting for a decision, applied as a move to an existing task, turned into a new task, or put aside. */
enum class NoticeResolution(val wire: String) {
    None("none"),
    Applied("applied"),
    NewTask("newTask"),
    Dismissed("dismissed"),
    ;

    companion object {
        fun fromWire(wire: String): NoticeResolution? = noticeResolutionFromWire(wire)?.toDomain()
    }
}

/** One outside message, as it was admitted. */
data class Notice(
    val id: String,
    val userId: String,
    val sourceKind: SourceKind,
    val sourceValue: String,
    val title: String,
    val sentence: String?,
    val receivedAt: Long,
    val externalId: String?,
    val resolution: NoticeResolution,
    val resolvedAt: Long?,
    val createdAt: Long,
    override val updatedAt: Long,
) : Timestamped

/** A sender address or an app whose notices may be kept at all. */
data class WatchedSource(
    val id: String,
    val userId: String,
    val kind: SourceKind,
    val value: String,
    val label: String,
    val createdAt: Long,
    override val updatedAt: Long,
) : Timestamped

/** A rule on a Reminder: notices from [sourceValue] that mention one of [terms] may be proposed against it. */
data class NoticeRule(
    val sourceKind: SourceKind,
    val sourceValue: String,
    val terms: List<String> = emptyList(),
)

/** The canonical spelling of a source, or null when it cannot be one. */
fun normalizeSourceValue(kind: SourceKind, raw: String): String? =
    ffiNormalizeSourceValue(kind.toFfi(), raw)

/** "water bill, collection": the words a person typed, split and cleaned. Empty entries are dropped. */
fun parseNoticeTerms(text: String): List<String> = ffiParseNoticeTerms(text)

fun noticeRulesToJson(rules: List<NoticeRule>): JsonArray =
    parseJsonArray(ffiCall { ffiNoticeRulesToJson(rules.map(NoticeRule::toFfi)) })

/** Reads [value] back, or returns an empty list for anything that is not a well-formed array of rules. */
fun noticeRulesFromJson(value: JsonElement?): List<NoticeRule> =
    ffiNoticeRulesFromJson(value?.toString()).map(FfiNoticeRule::toDomain)
