package com.taskrx.mobile.ui.forms

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.taskrx.core.template.Template
import com.taskrx.mobile.R
import com.taskrx.mobile.ui.TaskRxColors
import com.taskrx.mobile.ui.components.FieldLabel

/**
 * Horizontal picker of saved Reminder Templates shown at the top of Add / New Reminder screens.
 * Tapping a template's label prefills the form; tapping its separate `×` button deletes it.
 */
@Composable
fun TemplatePickerRow(
    templates: List<Template>,
    onApply: (Template) -> Unit,
    onDelete: (Template) -> Unit,
    modifier: Modifier = Modifier,
) {
    if (templates.isEmpty()) return
    Column(modifier.fillMaxWidth().testTag("from_template_section")) {
        FieldLabel(stringResource(R.string.form_from_template_label), Modifier.padding(top = 0.dp))
        LazyRow(
            modifier = Modifier.fillMaxWidth().padding(top = 6.dp, bottom = 8.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            items(templates, key = { it.id }) { template ->
                val label =
                    buildString {
                        append(template.name)
                        if (!template.dosage.isNullOrBlank()) {
                            append(" · ")
                            append(template.dosage)
                        }
                    }
                val useTemplateCd = stringResource(R.string.form_use_template_cd, template.name)
                val deleteTemplateCd = stringResource(R.string.form_delete_template_cd, template.name)
                Surface(
                    shape = RoundedCornerShape(8.dp),
                    color = TaskRxColors.PanelBlue,
                    border = BorderStroke(1.dp, TaskRxColors.Outline),
                ) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text(
                            label,
                            style = MaterialTheme.typography.bodyMedium,
                            fontWeight = FontWeight.Medium,
                            modifier =
                                Modifier
                                    .testTag("template_chip_${template.id}")
                                    .clickable(
                                        role = Role.Button,
                                        onClickLabel = useTemplateCd,
                                    ) { onApply(template) }
                                    .padding(start = 12.dp, top = 8.dp, bottom = 8.dp, end = 6.dp),
                        )
                        Text(
                            "×",
                            color = TaskRxColors.Secondary,
                            fontWeight = FontWeight.Bold,
                            modifier =
                                Modifier
                                    .testTag("delete_template_${template.id}")
                                    .clickable(
                                        role = Role.Button,
                                        onClickLabel = deleteTemplateCd,
                                    ) { onDelete(template) }
                                    .semantics { contentDescription = deleteTemplateCd }
                                    .padding(start = 6.dp, top = 8.dp, bottom = 8.dp, end = 10.dp),
                        )
                    }
                }
            }
        }
    }
}
