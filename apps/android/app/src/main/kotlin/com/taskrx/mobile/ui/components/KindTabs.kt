package com.taskrx.mobile.ui.components

import androidx.annotation.StringRes
import androidx.compose.material3.PrimaryTabRow
import androidx.compose.material3.Tab
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import com.taskrx.core.domain.ReminderKind
import com.taskrx.mobile.R

/** The tab's word resource for a Kind: plural, because it names a list. */
@StringRes
fun tabWordRes(kind: ReminderKind): Int =
    when (kind) {
        ReminderKind.Medication -> R.string.common_tab_medications
        ReminderKind.Task -> R.string.common_tab_tasks
    }

/**
 * Two tabs, Medications first, so the two Kinds are never read as one pile. [counts] is how
 * many in each still want an answer; a count of zero is left off, so a number on a tab always
 * means something is waiting there.
 */
@Composable
fun KindTabs(
    selected: ReminderKind,
    counts: Map<ReminderKind, Int>,
    onSelect: (ReminderKind) -> Unit,
    modifier: Modifier = Modifier,
) {
    PrimaryTabRow(selectedTabIndex = ReminderKind.entries.indexOf(selected), modifier = modifier) {
        for (kind in listOf(ReminderKind.Medication, ReminderKind.Task)) {
            val count = counts[kind] ?: 0
            val word = stringResource(tabWordRes(kind))
            val cd = if (count > 0) stringResource(R.string.common_tab_count_cd, word, count) else word
            val label = if (count > 0) stringResource(R.string.common_tab_count_label, word, count) else word
            Tab(
                selected = kind == selected,
                onClick = { onSelect(kind) },
                modifier = Modifier.semantics { contentDescription = cd },
                text = {
                    Text(
                        label,
                        fontWeight = if (kind == selected) FontWeight.Bold else FontWeight.Normal,
                    )
                },
            )
        }
    }
}
