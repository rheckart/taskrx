package com.taskrx.mobile.ui.components

import android.graphics.BitmapFactory
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.taskrx.mobile.R
import com.taskrx.mobile.images.LabelImage
import com.taskrx.mobile.ui.TaskRxColors

/**
 * Displays an official manufacturer label/package image cached by RxCUI so the person can
 * verify they are holding the right box. Renders nothing when [labelImage] is null or
 * undecodable.
 */
@Composable
fun PillLabelImage(
    labelImage: LabelImage?,
    medicationName: String,
    modifier: Modifier = Modifier,
) {
    val bitmap =
        remember(labelImage) {
            labelImage?.bytes?.takeIf { it.isNotEmpty() }?.let { bytes ->
                runCatching { BitmapFactory.decodeByteArray(bytes, 0, bytes.size)?.asImageBitmap() }.getOrNull()
            }
        } ?: return

    Column(
        modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(8.dp))
            .background(TaskRxColors.Panel)
            .padding(12.dp)
            .testTag("pill_label_image_card"),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Image(
            bitmap = bitmap,
            contentDescription = stringResource(R.string.common_pill_label_image_cd, medicationName),
            contentScale = ContentScale.Fit,
            modifier =
                Modifier
                    .fillMaxWidth()
                    .heightIn(max = 180.dp)
                    .clip(RoundedCornerShape(6.dp))
                    .testTag("pill_label_image"),
        )
        Text(
            stringResource(R.string.common_pill_label_caption),
            Modifier.padding(top = 6.dp),
            color = TaskRxColors.Secondary,
            fontSize = 12.sp,
        )
    }
}
