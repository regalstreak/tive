package app.tive

import android.Manifest
import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Matrix
import android.media.ExifInterface
import android.net.Uri
import android.provider.OpenableColumns
import android.util.Base64
import android.util.Log
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.result.contract.ActivityResultContracts.PickVisualMedia.ImageOnly
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalContext
import androidx.core.content.FileProvider
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.ByteArrayOutputStream
import java.io.File

/** Ways to add files to a message. */
class Pickers(val photos: () -> Unit, val camera: () -> Unit, val files: () -> Unit)

val picking = MainScope()

suspend fun add(context: Context, store: Store, uri: Uri) {
    val file = attach(context, uri)
    if (file != null) draft.files += file
    // What an agent cannot be shown goes to the computer as it is, for it to work with.
    else store.sendFiles(listOf(uri)) { paths -> draft.put((draft.text.trimEnd() + " " + paths.joinToString(" ") { "`$it`" }).trimStart() + " ") }
}

/** Has to live as long as the screen: the sheet that asks is gone by the time something is picked. */
@Composable
fun rememberPickers(store: Store): Pickers {
    val context = LocalContext.current.applicationContext
    fun add(uris: List<Uri>) {
        picking.launch {
            for (uri in uris) add(context, store, uri)
        }
    }
    val photos = rememberLauncherForActivityResult(ActivityResultContracts.PickMultipleVisualMedia(6)) { add(it) }
    val files = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { add(it) }
    val photo = remember { File(context.cacheDir, "photo.jpg") }
    val target = remember { FileProvider.getUriForFile(context, "${context.packageName}.files", photo) }
    val camera = rememberLauncherForActivityResult(ActivityResultContracts.TakePicture()) { taken ->
        if (taken) add(listOf(target))
    }
    // Asked for, since pairing lists the camera among what the app uses.
    val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        if (granted) camera.launch(target) else store.toast = "Allow the camera in your phone's settings"
    }
    return Pickers(
        { photos.launch(PickVisualMediaRequest(ImageOnly)) },
        { ask.launch(Manifest.permission.CAMERA) },
        { files.launch(arrayOf("*/*")) },
    )
}

private const val MOST_TEXT = 512 * 1024

suspend fun attach(context: Context, uri: Uri): Outgoing? = withContext(Dispatchers.IO) {
    runCatching {
        val resolver = context.contentResolver
        val name = resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
            ?.use { if (it.moveToFirst()) it.getString(0) else null } ?: "file"
        val bytes = resolver.openInputStream(uri)!!.use { it.readBytes() }
        if (resolver.getType(uri).orEmpty().startsWith("image/")) {
            BitmapFactory.decodeByteArray(bytes, 0, bytes.size)?.let { return@runCatching outgoing(name, upright(bytes, it)) }
        }
        if (bytes.size > MOST_TEXT || 0.toByte() in bytes) return@runCatching null
        Outgoing(name, "text/plain", bytes.decodeToString(), true, null)
    }.onFailure { Log.w("Tive", "cannot attach", it) }.getOrNull()
}

/** Cameras note which way is up instead of turning the picture. */
private fun upright(bytes: ByteArray, bitmap: Bitmap): Bitmap {
    val turn = ExifInterface(bytes.inputStream()).getAttributeInt(ExifInterface.TAG_ORIENTATION, 1)
    val degrees = mapOf(3 to 180f, 6 to 90f, 8 to 270f)[turn] ?: return bitmap
    return Bitmap.createBitmap(bitmap, 0, 0, bitmap.width, bitmap.height, Matrix().apply { postRotate(degrees) }, true)
}

/** Made smaller: agents see no more in a larger one, and phones send it slowly. */
fun outgoing(name: String, bitmap: Bitmap): Outgoing {
    fun jpeg(most: Int, quality: Int): ByteArray {
        val scale = (most.toFloat() / maxOf(bitmap.width, bitmap.height)).coerceAtMost(1f)
        fun side(length: Int) = (length * scale).toInt().coerceAtLeast(1)
        val small = Bitmap.createScaledBitmap(bitmap, side(bitmap.width), side(bitmap.height), true)
        return ByteArrayOutputStream().also { small.compress(Bitmap.CompressFormat.JPEG, quality, it) }.toByteArray()
    }
    val data = Base64.encodeToString(jpeg(2000, 88), Base64.NO_WRAP)
    return Outgoing(name.substringBeforeLast('.') + ".jpg", "image/jpeg", data, false, jpeg(240, 80))
}
