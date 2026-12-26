package app.tive

import android.Manifest
import android.content.pm.PackageManager
import android.os.SystemClock
import android.util.Size
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import androidx.camera.core.Preview
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.google.zxing.BarcodeFormat
import com.google.zxing.BinaryBitmap
import com.google.zxing.DecodeHintType
import com.google.zxing.PlanarYUVLuminanceSource
import com.google.zxing.common.HybridBinarizer
import com.google.zxing.qrcode.QRCodeReader
import java.util.concurrent.Executors

/** Points the camera at the code the Mac app shows. Without a way back, it is the very first thing anyone sees. */
@Composable
fun PairPage(store: Store, onBack: (() -> Unit)?, onDone: () -> Unit) = Column(Modifier.fillMaxSize()) {
    val context = LocalContext.current
    var allowed by remember {
        mutableStateOf(ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED)
    }
    val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        allowed = granted
        if (!granted) store.toast = "Allow the camera in your phone's settings, or paste the link instead"
    }
    var link by remember { mutableStateOf("") }
    var problem by remember { mutableStateOf<String?>(null) }
    fun pair(code: String) {
        problem = store.askToPair(code.trim(), onDone)
    }

    if (onBack == null) Spacer(Modifier.statusBarsPadding().height(28.dp)) else PageHead("Connect a computer", onBack)
    Column(
        Modifier.weight(1f).imePadding().verticalScroll(rememberScrollState()).padding(horizontal = 28.dp).navigationBarsPadding(),
        Arrangement.spacedBy(10.dp), Alignment.CenterHorizontally,
    ) {
        if (onBack == null) {
            Txt("Tive", size = 34.sp, weight = FontWeight.SemiBold)
            Txt("Your computer's agents, from anywhere", Modifier.padding(bottom = 14.dp), size = 16.sp, color = colors.muted)
        }
        val shape = RoundedCornerShape(30.dp)
        val frame = Modifier.widthIn(max = 340.dp).fillMaxWidth().aspectRatio(1f).clip(shape).background(colors.raised)
        Box(frame.border(1.dp, colors.hairline, shape), Alignment.Center) {
            if (allowed) {
                Scanner { if (store.questions.isEmpty()) pair(it) }
                Box(Modifier.fillMaxSize(0.62f).border(3.dp, Color.White.copy(alpha = 0.85f), RoundedCornerShape(24.dp)))
            } else {
                Pill("Scan the code", primary = true) { ask.launch(Manifest.permission.CAMERA) }
            }
        }
        val how = "In Tive on your computer, open Settings, then Devices, and scan the code there."
        Txt(how, Modifier.padding(top = 8.dp, bottom = 12.dp), color = colors.muted, align = TextAlign.Center)
        Field(
            link, "Or paste the link",
            keys = KeyboardOptions(
                autoCorrectEnabled = false, capitalization = KeyboardCapitalization.None, keyboardType = KeyboardType.Uri,
            ),
        ) { link = it }
        problem?.let { Txt(it, color = colors.removed, size = 14.sp) }
        if (link.isNotBlank()) Pill("Connect", Modifier.fillMaxWidth(), primary = true) { pair(link) }
        Spacer(Modifier.height(16.dp))
    }
}

@Composable
private fun Scanner(onCode: (String) -> Unit) {
    val context = LocalContext.current
    val owner = LocalLifecycleOwner.current
    val found by rememberUpdatedState(onCode)
    val view = remember { PreviewView(context).apply { implementationMode = PreviewView.ImplementationMode.COMPATIBLE } }
    DisposableEffect(owner) {
        val main = ContextCompat.getMainExecutor(context)
        val worker = Executors.newSingleThreadExecutor()
        val providing = ProcessCameraProvider.getInstance(context)
        var over = false
        providing.addListener({
            if (over) return@addListener
            val preview = Preview.Builder().build().apply { surfaceProvider = view.surfaceProvider }
            // Sharper than usual, for a code at arm's length.
            val size = ResolutionStrategy(Size(1280, 960), ResolutionStrategy.FALLBACK_RULE_CLOSEST_HIGHER_THEN_LOWER)
            val sharp = ResolutionSelector.Builder().setResolutionStrategy(size).build()
            val analysis = ImageAnalysis.Builder().setResolutionSelector(sharp).build()
            var last = ""
            var seen = 0L
            analysis.setAnalyzer(worker) { image ->
                val code = image.use { read(it) } ?: return@setAnalyzer
                main.execute {
                    // The same code stays in view for a while; other codes are not for us.
                    // Pointed at once more, it is meant again.
                    if (SystemClock.elapsedRealtime() - seen > 2000) last = ""
                    if (!over && code != last) {
                        last = code
                        found(code)
                    }
                    seen = SystemClock.elapsedRealtime()
                }
            }
            runCatching { providing.get().bindToLifecycle(owner, CameraSelector.DEFAULT_BACK_CAMERA, preview, analysis) }
        }, main)
        onDispose {
            over = true
            if (providing.isDone) providing.get().unbindAll()
            worker.shutdown()
        }
    }
    AndroidView({ view }, Modifier.fillMaxSize())
}

private val hints = mapOf(DecodeHintType.TRY_HARDER to true, DecodeHintType.POSSIBLE_FORMATS to listOf(BarcodeFormat.QR_CODE))

private fun read(image: ImageProxy): String? {
    val plane = image.planes[0]
    val bytes = ByteArray(plane.buffer.remaining()).also { plane.buffer.get(it) }
    val rows = minOf(image.height, bytes.size / plane.rowStride)
    val light = PlanarYUVLuminanceSource(bytes, plane.rowStride, rows, 0, 0, minOf(image.width, plane.rowStride), rows, false)
    return runCatching { QRCodeReader().decode(BinaryBitmap(HybridBinarizer(light)), hints).text }.getOrNull()
}
