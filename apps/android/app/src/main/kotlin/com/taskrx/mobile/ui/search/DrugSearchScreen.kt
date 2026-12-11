package com.taskrx.mobile.ui.search

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import com.taskrx.mobile.R
import com.taskrx.mobile.ui.TaskRxColors
import com.taskrx.mobile.ui.components.Centered

/** The search box and what it found, drawn from [state]. [onPick] is told the match; where it goes is the caller's. */
@Composable
fun DrugSearchContent(
    state: DrugSearchState,
    onQuery: (String) -> Unit,
    onPick: (DrugMatch) -> Unit,
    modifier: Modifier = Modifier,
) {
    Column(modifier.fillMaxSize()) {
        OutlinedTextField(
            value = state.query,
            onValueChange = onQuery,
            modifier = Modifier.fillMaxWidth().padding(16.dp),
            singleLine = true,
            label = { Text(stringResource(R.string.search_drug_name_label)) },
            placeholder = { Text(stringResource(R.string.search_placeholder)) },
        )
        when (val status = state.status) {
            SearchStatus.Idle -> Hint(stringResource(R.string.search_idle_hint))
            SearchStatus.Searching -> Centered { CircularProgressIndicator() }
            SearchStatus.Unavailable ->
                Centered {
                    Text(stringResource(R.string.search_offline_title), fontWeight = FontWeight.SemiBold, textAlign = TextAlign.Center)
                    Text(
                        stringResource(R.string.search_offline_body),
                        Modifier.padding(top = 8.dp),
                        color = TaskRxColors.Secondary,
                        textAlign = TextAlign.Center,
                    )
                }
            is SearchStatus.Failed -> Centered { Text(stringResource(R.string.search_failed_fmt, status.message), color = TaskRxColors.Error, textAlign = TextAlign.Center) }
            is SearchStatus.Done ->
                if (status.results.isEmpty()) {
                    Hint(stringResource(R.string.search_no_matches, state.query.trim()))
                } else {
                    LazyColumn(Modifier.fillMaxSize()) {
                        items(status.results, key = { it.rxcui }) { match ->
                            Column(
                                Modifier
                                    .fillMaxWidth()
                                    .clickable(role = Role.Button, onClick = { onPick(match) })
                                    .padding(horizontal = 16.dp, vertical = 12.dp),
                            ) {
                                Text(match.name, style = MaterialTheme.typography.bodyLarge, fontWeight = FontWeight.Medium)
                                Text(stringResource(R.string.search_rxcui, match.rxcui), color = TaskRxColors.Secondary, style = MaterialTheme.typography.bodySmall)
                            }
                            HorizontalDivider(color = TaskRxColors.Divider)
                        }
                    }
                }
        }
    }
}

@Composable
private fun Hint(text: String) {
    Centered { Text(text, color = TaskRxColors.Secondary, textAlign = TextAlign.Center) }
}
