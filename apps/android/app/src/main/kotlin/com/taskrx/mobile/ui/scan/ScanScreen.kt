package com.taskrx.mobile.ui.scan

import android.Manifest
import android.content.pm.PackageManager
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.annotation.OptIn
import androidx.camera.core.CameraSelector
import androidx.camera.core.ExperimentalGetImage
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.Preview
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.google.mlkit.vision.barcode.BarcodeScanning
import com.google.mlkit.vision.common.InputImage
import com.taskrx.core.barcode.NdcErrorKind
import com.taskrx.core.barcode.NdcNormalization
import com.taskrx.mobile.R
import com.taskrx.mobile.sync.NdcCandidate
import com.taskrx.mobile.ui.TaskRxColors
import com.taskrx.mobile.ui.components.ErrorText
import com.taskrx.mobile.ui.components.FieldLabel
import com.taskrx.mobile.ui.components.HintText
import com.taskrx.mobile.ui.components.PrimaryButton
import java.util.concurrent.Executors

/**
 * Barcode / NDC scan screen with CameraX + ML Kit scanning and an always-available manual NDC
 * fallback. Never guesses when multiple candidates match; always lets the person confirm or pick.
 */
@Composable
fun ScanContent(
    state: ScanState,
    onManualNdcChange: (String) -> Unit,
    onSubmitManualNdc: () -> Unit,
    onCameraBarcode: (String) -> Unit,
    onFallbackNameChange: (String) -> Unit,
    onConfirmCandidate: (NdcCandidate) -> Unit,
    onContinueManually: () -> Unit,
    onScanAgain: () -> Unit,
    modifier: Modifier = Modifier,
    hasCamera: Boolean? = null,
    initialCameraPermissionGranted: Boolean? = null,
    cameraPreview: (@Composable (scanningActive: Boolean, onBarcode: (String) -> Unit) -> Unit)? = null,
) {
    val context = LocalContext.current
    val cameraAvailable =
        hasCamera ?: remember(context) { context.packageManager.hasSystemFeature(PackageManager.FEATURE_CAMERA_ANY) }
    var permissionGranted by remember(context, initialCameraPermissionGranted) {
        mutableStateOf(
            initialCameraPermissionGranted
                ?: (ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED),
        )
    }
    var permissionDenied by remember { mutableStateOf(false) }
    val permissionLauncher =
        rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
            permissionGranted = granted
            permissionDenied = !granted
        }

    Column(
        modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(16.dp),
    ) {
        if (!cameraAvailable) {
            InfoBanner(
                title = stringResource(R.string.scan_camera_unavailable_title),
                body = stringResource(R.string.scan_camera_unavailable_body),
                modifier = Modifier.testTag("camera_unavailable_banner"),
            )
        } else if (!permissionGranted) {
            Column(
                Modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(8.dp))
                    .background(TaskRxColors.PanelBlue)
                    .padding(16.dp)
                    .testTag("camera_permission_card"),
            ) {
                Text(
                    stringResource(R.string.scan_permission_title),
                    style = MaterialTheme.typography.titleSmall,
                    fontWeight = FontWeight.SemiBold,
                )
                Text(
                    stringResource(
                        if (permissionDenied) R.string.scan_permission_denied_body else R.string.scan_permission_rationale_body,
                    ),
                    Modifier.padding(top = 6.dp),
                    style = MaterialTheme.typography.bodySmall,
                    color = TaskRxColors.Secondary,
                )
                PrimaryButton(
                    label = stringResource(R.string.scan_allow_camera),
                    onClick = { permissionLauncher.launch(Manifest.permission.CAMERA) },
                    modifier = Modifier.padding(top = 12.dp).testTag("request_camera_permission_button"),
                )
            }
        } else {
            Box(
                Modifier
                    .fillMaxWidth()
                    .height(220.dp)
                    .clip(RoundedCornerShape(10.dp))
                    .background(TaskRxColors.Panel)
                    .testTag("camera_preview_container"),
            ) {
                if (cameraPreview != null) {
                    cameraPreview(state.cameraScanningActive, onCameraBarcode)
                } else {
                    CameraBarcodePreview(
                        scanningActive = state.cameraScanningActive,
                        onBarcodeDetected = onCameraBarcode,
                        modifier = Modifier.fillMaxSize(),
                    )
                }
            }
            HintText(
                stringResource(
                    if (state.cameraScanningActive) R.string.scan_camera_hint_active else R.string.scan_camera_hint_paused,
                ),
                Modifier.padding(top = 6.dp),
            )
        }

        Spacer(Modifier.height(16.dp))

        when (val status = state.status) {
            ScanStatus.Ready -> Unit
            is ScanStatus.ParseError -> {
                val parseErrorText =
                    when (status.kind) {
                        NdcErrorKind.Empty -> stringResource(R.string.scan_parse_error_empty)
                        NdcErrorKind.InvalidCheckDigit -> stringResource(R.string.scan_parse_error_check_digit)
                        NdcErrorKind.NotUsNdcPrefix -> stringResource(R.string.scan_parse_error_non_us_prefix)
                        NdcErrorKind.InvalidFormat -> status.message.ifBlank { stringResource(R.string.scan_parse_error_invalid_format) }
                    }
                Column(
                    Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(8.dp))
                        .background(TaskRxColors.ErrorTint)
                        .padding(12.dp)
                        .testTag("scan_parse_error"),
                ) {
                    Text(
                        stringResource(R.string.scan_parse_error_title),
                        color = TaskRxColors.Error,
                        fontWeight = FontWeight.Bold,
                    )
                    ErrorText(parseErrorText)
                    TextButton(onClick = onScanAgain, modifier = Modifier.padding(top = 4.dp)) {
                        Text(stringResource(R.string.scan_again))
                    }
                }
            }
            is ScanStatus.LookingUp -> {
                Row(
                    Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(8.dp))
                        .background(TaskRxColors.PanelBlue)
                        .padding(16.dp)
                        .testTag("scan_looking_up"),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp)
                    Spacer(Modifier.width(12.dp))
                    Column {
                        Text(stringResource(R.string.scan_looking_up), fontWeight = FontWeight.SemiBold)
                        Text(
                            stringResource(R.string.scan_ndc_label, displayNdcLabel(status.normalization)),
                            style = MaterialTheme.typography.bodySmall,
                            color = TaskRxColors.Secondary,
                        )
                    }
                }
            }
            is ScanStatus.SingleMatch -> {
                Column(
                    Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(8.dp))
                        .background(TaskRxColors.SuccessTint)
                        .padding(14.dp)
                        .testTag("scan_single_match"),
                ) {
                    Text(
                        stringResource(R.string.scan_match_found),
                        color = TaskRxColors.SuccessText,
                        fontSize = 12.sp,
                        fontWeight = FontWeight.Bold,
                    )
                    Text(
                        stringResource(R.string.scan_ndc_label, displayNdcLabel(status.normalization)),
                        Modifier.padding(top = 2.dp, bottom = 8.dp),
                        style = MaterialTheme.typography.bodySmall,
                        color = TaskRxColors.Secondary,
                    )
                    CandidateDetails(status.candidate)
                    PrimaryButton(
                        label = stringResource(R.string.scan_use_medication),
                        onClick = { onConfirmCandidate(status.candidate) },
                        modifier = Modifier.padding(top = 12.dp).testTag("scan_apply_single_match"),
                    )
                    TextButton(onClick = onScanAgain, modifier = Modifier.padding(top = 4.dp)) {
                        Text(stringResource(R.string.scan_again))
                    }
                }
            }
            is ScanStatus.MultipleMatches -> {
                Column(
                    Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(8.dp))
                        .background(TaskRxColors.WarnTint)
                        .padding(14.dp)
                        .testTag("scan_multiple_matches"),
                ) {
                    Text(
                        stringResource(R.string.scan_multiple_matches),
                        color = TaskRxColors.WarnText,
                        fontSize = 12.sp,
                        fontWeight = FontWeight.Bold,
                    )
                    Text(
                        stringResource(R.string.scan_multiple_matches_body, displayNdcLabel(status.normalization)),
                        Modifier.padding(top = 4.dp, bottom = 10.dp),
                        style = MaterialTheme.typography.bodySmall,
                        color = TaskRxColors.WarnText,
                    )
                    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        for (candidate in status.candidates) {
                            val selectCd = stringResource(R.string.scan_select_candidate_cd, candidate.name)
                            Surface(
                                shape = RoundedCornerShape(8.dp),
                                color = MaterialTheme.colorScheme.surface,
                                border = BorderStroke(1.dp, TaskRxColors.Outline),
                                modifier =
                                    Modifier
                                        .fillMaxWidth()
                                        .testTag("ndc_candidate_${candidate.rxcui}")
                                        .clickable(role = Role.Button) { onConfirmCandidate(candidate) }
                                        .semantics(mergeDescendants = true) {
                                            contentDescription = selectCd
                                        },
                            ) {
                                Box(Modifier.padding(12.dp)) {
                                    CandidateDetails(candidate)
                                }
                            }
                        }
                    }
                    TextButton(onClick = onScanAgain, modifier = Modifier.padding(top = 6.dp)) {
                        Text(stringResource(R.string.scan_again))
                    }
                }
            }
            is ScanStatus.NoMatches -> {
                FallbackPanel(
                    title = stringResource(R.string.scan_no_matches_title),
                    body = stringResource(R.string.scan_no_matches_body),
                    normalization = status.normalization,
                    fallbackName = state.fallbackName,
                    onFallbackNameChange = onFallbackNameChange,
                    onContinueManually = onContinueManually,
                    onScanAgain = onScanAgain,
                    tag = "scan_no_matches",
                )
            }
            is ScanStatus.Offline -> {
                FallbackPanel(
                    title = stringResource(R.string.scan_offline_title),
                    body = stringResource(R.string.scan_offline_body),
                    normalization = status.normalization,
                    fallbackName = state.fallbackName,
                    onFallbackNameChange = onFallbackNameChange,
                    onContinueManually = onContinueManually,
                    onScanAgain = onScanAgain,
                    tag = "scan_offline",
                )
            }
            is ScanStatus.LookupFailed -> {
                FallbackPanel(
                    title = stringResource(R.string.scan_lookup_failed_title),
                    body = stringResource(R.string.scan_lookup_failed_body, status.message),
                    normalization = status.normalization,
                    fallbackName = state.fallbackName,
                    onFallbackNameChange = onFallbackNameChange,
                    onContinueManually = onContinueManually,
                    onScanAgain = onScanAgain,
                    tag = "scan_lookup_failed",
                )
            }
        }

        HorizontalDivider(Modifier.padding(vertical = 16.dp), color = TaskRxColors.Divider)

        FieldLabel(stringResource(R.string.scan_manual_ndc_label), Modifier.padding(top = 0.dp))
        HintText(stringResource(R.string.scan_manual_ndc_hint))
        OutlinedTextField(
            value = state.manualNdc,
            onValueChange = onManualNdcChange,
            modifier = Modifier.fillMaxWidth().padding(top = 8.dp).testTag("manual_ndc_input"),
            singleLine = true,
            label = { Text(stringResource(R.string.scan_ndc_field_label)) },
            placeholder = { Text(stringResource(R.string.scan_ndc_field_placeholder)) },
        )
        PrimaryButton(
            label = stringResource(R.string.scan_lookup_button),
            onClick = onSubmitManualNdc,
            modifier = Modifier.padding(top = 12.dp).testTag("manual_ndc_submit_button"),
            enabled = state.canSubmitManual,
            busy = state.status is ScanStatus.LookingUp,
        )
    }
}

@Composable
private fun CandidateDetails(candidate: NdcCandidate) {
    Column(Modifier.fillMaxWidth()) {
        Text(
            candidate.name,
            style = MaterialTheme.typography.bodyLarge,
            fontWeight = FontWeight.SemiBold,
        )
        val details = listOfNotNull(candidate.strength, candidate.dosageForm).joinToString(" · ")
        if (details.isNotEmpty()) {
            Text(
                details,
                Modifier.padding(top = 2.dp),
                style = MaterialTheme.typography.bodyMedium,
                color = TaskRxColors.BodyText,
            )
        }
        Text(
            stringResource(R.string.scan_candidate_meta, formatCandidateNdc(candidate.ndc), candidate.rxcui),
            Modifier.padding(top = 2.dp),
            style = MaterialTheme.typography.bodySmall,
            color = TaskRxColors.Secondary,
        )
    }
}

@Composable
private fun FallbackPanel(
    title: String,
    body: String,
    normalization: NdcNormalization,
    fallbackName: String,
    onFallbackNameChange: (String) -> Unit,
    onContinueManually: () -> Unit,
    onScanAgain: () -> Unit,
    tag: String,
) {
    Column(
        Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(8.dp))
            .background(TaskRxColors.PanelBlue)
            .padding(14.dp)
            .testTag(tag),
    ) {
        Text(title, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
        Text(
            stringResource(R.string.scan_normalized_ndc, displayNdcLabel(normalization)),
            Modifier.padding(top = 4.dp),
            style = MaterialTheme.typography.bodyMedium,
            fontWeight = FontWeight.Medium,
        )
        Text(
            body,
            Modifier.padding(top = 4.dp),
            style = MaterialTheme.typography.bodySmall,
            color = TaskRxColors.Secondary,
        )
        OutlinedTextField(
            value = fallbackName,
            onValueChange = onFallbackNameChange,
            modifier = Modifier.fillMaxWidth().padding(top = 10.dp).testTag("scan_fallback_name_input"),
            singleLine = true,
            label = { Text(stringResource(R.string.scan_fallback_name_label)) },
            placeholder = { Text(stringResource(R.string.scan_fallback_name_placeholder)) },
        )
        PrimaryButton(
            label = stringResource(R.string.scan_fallback_continue),
            onClick = onContinueManually,
            modifier = Modifier.padding(top = 12.dp).testTag("scan_fallback_continue_button"),
        )
        TextButton(onClick = onScanAgain, modifier = Modifier.padding(top = 4.dp)) {
            Text(stringResource(R.string.scan_again))
        }
    }
}

@Composable
private fun InfoBanner(
    title: String,
    body: String,
    modifier: Modifier = Modifier,
) {
    Column(
        modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(8.dp))
            .background(TaskRxColors.PanelBlue)
            .padding(14.dp),
    ) {
        Text(title, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
        Text(body, Modifier.padding(top = 4.dp), style = MaterialTheme.typography.bodySmall, color = TaskRxColors.Secondary)
    }
}

@OptIn(ExperimentalGetImage::class)
@Composable
private fun CameraBarcodePreview(
    scanningActive: Boolean,
    onBarcodeDetected: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    val context = LocalContext.current
    val lifecycleOwner = LocalLifecycleOwner.current
    val latestActive by rememberUpdatedState(scanningActive)
    val latestOnBarcode by rememberUpdatedState(onBarcodeDetected)
    var bindError by remember { mutableStateOf<String?>(null) }

    val previewView = remember(context) {
        PreviewView(context).apply {
            scaleType = PreviewView.ScaleType.FILL_CENTER
        }
    }

    DisposableEffect(lifecycleOwner, previewView) {
        val executor = Executors.newSingleThreadExecutor()
        var disposed = false
        var boundProvider: ProcessCameraProvider? = null
        val scanner =
            runCatching { BarcodeScanning.getClient() }
                .onFailure { err ->
                    bindError = err.message ?: context.getString(R.string.scan_camera_error_fallback)
                }
                .getOrNull()
        val cameraProviderFuture =
            if (scanner != null) {
                runCatching { ProcessCameraProvider.getInstance(context) }
                    .onFailure { err ->
                        bindError = err.message ?: context.getString(R.string.scan_camera_error_fallback)
                    }
                    .getOrNull()
            } else {
                null
            }

        if (scanner != null && cameraProviderFuture != null) {
            val listener =
                Runnable {
                    if (disposed) return@Runnable
                    runCatching {
                        val provider = cameraProviderFuture.get()
                        if (disposed) return@runCatching
                        boundProvider = provider
                        val preview =
                            Preview.Builder().build().also {
                                it.surfaceProvider = previewView.surfaceProvider
                            }
                        val analysis =
                            ImageAnalysis.Builder()
                                .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
                                .build()
                        analysis.setAnalyzer(executor) { imageProxy ->
                            val mediaImage = imageProxy.image
                            if (disposed || mediaImage == null || !latestActive) {
                                imageProxy.close()
                                return@setAnalyzer
                            }
                            try {
                                val image = InputImage.fromMediaImage(mediaImage, imageProxy.imageInfo.rotationDegrees)
                                scanner
                                    .process(image)
                                    .addOnSuccessListener { barcodes ->
                                        if (disposed) return@addOnSuccessListener
                                        val value =
                                            barcodes.firstNotNullOfOrNull { barcode ->
                                                barcode.rawValue?.trim()?.takeIf { it.isNotEmpty() }
                                            }
                                        if (value != null) {
                                            latestOnBarcode(value)
                                        }
                                    }
                                    .addOnCompleteListener {
                                        imageProxy.close()
                                    }
                            } catch (_: Throwable) {
                                imageProxy.close()
                            }
                        }
                        val selector =
                            when {
                                provider.hasCamera(CameraSelector.DEFAULT_BACK_CAMERA) -> CameraSelector.DEFAULT_BACK_CAMERA
                                provider.hasCamera(CameraSelector.DEFAULT_FRONT_CAMERA) -> CameraSelector.DEFAULT_FRONT_CAMERA
                                else -> CameraSelector.DEFAULT_BACK_CAMERA
                            }
                        provider.unbindAll()
                        provider.bindToLifecycle(lifecycleOwner, selector, preview, analysis)
                        bindError = null
                    }.onFailure { err ->
                        if (!disposed) {
                            bindError = err.message ?: context.getString(R.string.scan_camera_error_fallback)
                        }
                    }
                }

            cameraProviderFuture.addListener(listener, ContextCompat.getMainExecutor(context))
        }

        onDispose {
            disposed = true
            runCatching { boundProvider?.unbindAll() }
            runCatching { scanner?.close() }
            executor.shutdown()
        }
    }

    if (bindError != null) {
        Box(modifier.padding(16.dp), contentAlignment = Alignment.Center) {
            Text(
                stringResource(R.string.scan_camera_preview_error, bindError ?: ""),
                style = MaterialTheme.typography.bodySmall,
                color = TaskRxColors.Secondary,
            )
        }
    } else {
        AndroidView(factory = { previewView }, modifier = modifier)
    }
}
