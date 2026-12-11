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
import com.taskrx.core.barcode.NdcNormalization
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
                title = "Camera not available",
                body = "This device does not report a camera. Enter the NDC printed on the medication bottle below.",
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
                    "Scan medication barcode",
                    style = MaterialTheme.typography.titleSmall,
                    fontWeight = FontWeight.SemiBold,
                )
                Text(
                    if (permissionDenied) {
                        "Camera permission was denied. You can allow camera access to scan bottle barcodes, or type the NDC below."
                    } else {
                        "Allow camera access to scan the barcode on your medication bottle. Nothing is saved until you confirm."
                    },
                    Modifier.padding(top = 6.dp),
                    style = MaterialTheme.typography.bodySmall,
                    color = TaskRxColors.Secondary,
                )
                PrimaryButton(
                    label = "Allow camera",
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
                if (state.cameraScanningActive) {
                    "Point the camera at the barcode on the medication bottle."
                } else {
                    "Camera paused while showing results below."
                },
                Modifier.padding(top = 6.dp),
            )
        }

        Spacer(Modifier.height(16.dp))

        when (val status = state.status) {
            ScanStatus.Ready -> Unit
            is ScanStatus.ParseError -> {
                Column(
                    Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(8.dp))
                        .background(TaskRxColors.ErrorTint)
                        .padding(12.dp)
                        .testTag("scan_parse_error"),
                ) {
                    Text(
                        "Could not read NDC",
                        color = TaskRxColors.Error,
                        fontWeight = FontWeight.Bold,
                    )
                    ErrorText(status.message)
                    TextButton(onClick = onScanAgain, modifier = Modifier.padding(top = 4.dp)) {
                        Text("Scan again")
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
                        Text("Looking up medication…", fontWeight = FontWeight.SemiBold)
                        Text(
                            "NDC ${displayNdcLabel(status.normalization)}",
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
                        "MATCH FOUND",
                        color = TaskRxColors.SuccessText,
                        fontSize = 12.sp,
                        fontWeight = FontWeight.Bold,
                    )
                    Text(
                        "NDC ${displayNdcLabel(status.normalization)}",
                        Modifier.padding(top = 2.dp, bottom = 8.dp),
                        style = MaterialTheme.typography.bodySmall,
                        color = TaskRxColors.Secondary,
                    )
                    CandidateDetails(status.candidate)
                    PrimaryButton(
                        label = "Use this medication",
                        onClick = { onConfirmCandidate(status.candidate) },
                        modifier = Modifier.padding(top = 12.dp).testTag("scan_apply_single_match"),
                    )
                    TextButton(onClick = onScanAgain, modifier = Modifier.padding(top = 4.dp)) {
                        Text("Scan again")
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
                        "MULTIPLE MATCHES FOUND",
                        color = TaskRxColors.WarnText,
                        fontSize = 12.sp,
                        fontWeight = FontWeight.Bold,
                    )
                    Text(
                        "Choose the exact medication on your bottle (NDC ${displayNdcLabel(status.normalization)}).",
                        Modifier.padding(top = 4.dp, bottom = 10.dp),
                        style = MaterialTheme.typography.bodySmall,
                        color = TaskRxColors.WarnText,
                    )
                    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        for (candidate in status.candidates) {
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
                                            contentDescription = "Select ${candidate.name}"
                                        },
                            ) {
                                Box(Modifier.padding(12.dp)) {
                                    CandidateDetails(candidate)
                                }
                            }
                        }
                    }
                    TextButton(onClick = onScanAgain, modifier = Modifier.padding(top = 6.dp)) {
                        Text("Scan again")
                    }
                }
            }
            is ScanStatus.NoMatches -> {
                FallbackPanel(
                    title = "No RxNorm match found",
                    body = "No medication matched this NDC. Enter the medication name below to continue without losing your work.",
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
                    title = "Offline — lookup unavailable",
                    body = "We normalized the barcode, but RxNorm lookup needs a connection and sign-in. Enter the medication name below to continue manually.",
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
                    title = "Lookup failed",
                    body = "${status.message}. You can retry the scan or enter the medication name below.",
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

        FieldLabel("Manual NDC entry", Modifier.padding(top = 0.dp))
        HintText("Type a 10- or 11-digit NDC (with or without dashes) or barcode digits if the camera can\u2019t read the label.")
        OutlinedTextField(
            value = state.manualNdc,
            onValueChange = onManualNdcChange,
            modifier = Modifier.fillMaxWidth().padding(top = 8.dp).testTag("manual_ndc_input"),
            singleLine = true,
            label = { Text("NDC or barcode") },
            placeholder = { Text("e.g. 00093-1048-01") },
        )
        PrimaryButton(
            label = "Look up NDC",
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
            "NDC ${formatCandidateNdc(candidate.ndc)} · RxCUI ${candidate.rxcui}",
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
            "Normalized NDC: ${displayNdcLabel(normalization)}",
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
            label = { Text("Medication name (optional)") },
            placeholder = { Text("e.g. Metformin") },
        )
        PrimaryButton(
            label = "Continue to medication form",
            onClick = onContinueManually,
            modifier = Modifier.padding(top = 12.dp).testTag("scan_fallback_continue_button"),
        )
        TextButton(onClick = onScanAgain, modifier = Modifier.padding(top = 4.dp)) {
            Text("Scan again")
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
        val scanner = BarcodeScanning.getClient()
        val cameraProviderFuture = ProcessCameraProvider.getInstance(context)
        var boundProvider: ProcessCameraProvider? = null

        val listener =
            Runnable {
                runCatching {
                    val provider = cameraProviderFuture.get()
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
                        if (mediaImage == null || !latestActive) {
                            imageProxy.close()
                            return@setAnalyzer
                        }
                        val image = InputImage.fromMediaImage(mediaImage, imageProxy.imageInfo.rotationDegrees)
                        scanner
                            .process(image)
                            .addOnSuccessListener { barcodes ->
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
                    }
                    provider.unbindAll()
                    provider.bindToLifecycle(lifecycleOwner, CameraSelector.DEFAULT_BACK_CAMERA, preview, analysis)
                    bindError = null
                }.onFailure { err ->
                    bindError = err.message ?: "Camera unavailable"
                }
            }

        cameraProviderFuture.addListener(listener, ContextCompat.getMainExecutor(context))

        onDispose {
            runCatching { boundProvider?.unbindAll() }
            runCatching { scanner.close() }
            executor.shutdown()
        }
    }

    if (bindError != null) {
        Box(modifier.padding(16.dp), contentAlignment = Alignment.Center) {
            Text(
                "Could not start camera preview ($bindError). Use manual NDC entry below.",
                style = MaterialTheme.typography.bodySmall,
                color = TaskRxColors.Secondary,
            )
        }
    } else {
        AndroidView(factory = { previewView }, modifier = modifier)
    }
}
