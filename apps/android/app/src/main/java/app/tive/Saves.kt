package app.tive

import android.app.DownloadManager
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.provider.MediaStore
import android.util.Base64
import android.webkit.MimeTypeMap
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.io.OutputStream
import kotlinx.serialization.json.JsonPrimitive

/** A file of the computer on its way to Downloads. */
class Save(val sid: String, val path: String) {
    val name = plain(path.substringAfterLast('/'), 120)
    val mime = MimeTypeMap.getSingleton().getMimeTypeFromExtension(name.substringAfterLast('.', "").lowercase()) ?: "application/octet-stream"
    var got by mutableLongStateOf(0L)
    var size by mutableLongStateOf(0L)

    /** Where it is, once all of it is there. */
    var saved by mutableStateOf<Uri?>(null)
    var place: Uri? = null

    /** Where the next part starts. Apart from `got`, which is only to be looked at. */
    @Volatile var next = 0L
    var stream: OutputStream? = null
    var modified = 0L
}

/** Files come in parts, each asked for when the one before is written, so a lost connection loses nothing. */
class Saves(private val context: Context, private val store: Store) {
    /** By chat and path. */
    val all = mutableStateMapOf<Pair<String, String>, Save>()
    private val resolver get() = context.contentResolver

    fun start(path: String) {
        val sid = store.open ?: return
        if (Build.VERSION.SDK_INT < 29) {
            store.toast = "Saving files of your computer needs Android 10"
            return
        }
        if (all[sid to path]?.let { it.saved == null } == true) return
        val save = Save(sid, path)
        all[sid to path] = save
        ask(save, 0)
    }

    private fun ask(save: Save, from: Long) = store.request(
        "fetch_file", "sid" to JsonPrimitive(save.sid), "path" to JsonPrimitive(save.path), "from" to JsonPrimitive(from),
    )

    /** After a new connection, which knows nothing of what was asked over the last. */
    fun goOn() = all.values.filter { it.saved == null }.forEach { ask(it, it.next) }

    /** Off the main thread, with one part at a time. Returns what is to happen on it. */
    fun take(sid: String, path: String, from: Long, size: Long, modified: Long, data: String?, problem: String?): () -> Unit {
        val save = all[sid to path]?.takeIf { it.saved == null } ?: return {}
        if (problem != null || data == null) return stop(save, problem ?: "it could not be read")
        // Asked for twice, around a lost connection.
        if (from != save.next) return {}
        if (from > 0 && modified != save.modified) return stop(save, "it changed meanwhile")
        val bytes = Base64.decode(data, Base64.DEFAULT)
        val now = from + bytes.size
        val isDone = now >= size
        val written = runCatching {
            if (from == 0L) open(save, modified)
            save.stream!!.write(bytes)
            if (isDone) {
                save.stream!!.close()
                resolver.update(save.place!!, ContentValues().apply { put(MediaStore.Downloads.IS_PENDING, 0) }, null, null)
            }
        }
        if (written.isFailure) return stop(save, "there may be no room for it")
        if (!isDone && bytes.isEmpty()) return stop(save, "it could not be read")
        save.next = now
        return {
            save.size = size
            save.got = now
            if (isDone) {
                save.saved = save.place
                store.toast = "Saved ${save.name} to Downloads"
                store.feel(Feel.Yes)
            } else if (all[sid to path] === save) {
                ask(save, now)
            }
        }
    }

    private fun open(save: Save, modified: Long) {
        val about = ContentValues().apply {
            put(MediaStore.Downloads.DISPLAY_NAME, save.name)
            put(MediaStore.Downloads.MIME_TYPE, save.mime)
            put(MediaStore.Downloads.IS_PENDING, 1)
        }
        // A part that came twice leaves nothing behind.
        save.stream?.close()
        save.place?.let { resolver.delete(it, null, null) }
        save.place = resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, about)!!
        save.stream = resolver.openOutputStream(save.place!!)!!
        save.modified = modified
    }

    private fun stop(save: Save, why: String?): () -> Unit {
        runCatching { save.stream?.close() }
        save.place?.let { runCatching { resolver.delete(it, null, null) } }
        return {
            all.remove(save.sid to save.path, save)
            if (why != null) {
                store.toast = "Could not save ${save.name}: $why"
                store.feel(Feel.No)
            }
        }
    }

    fun cancel(save: Save) = stop(save, null)()

    /** They belong to the computer that was left. */
    fun cancelAll() = all.values.filter { it.saved == null }.forEach { cancel(it) }

    /** In the app for it, or else shows where it is. An app package goes by way of Downloads, which may install. */
    fun show(context: Context, save: Save) {
        val look = Intent(Intent.ACTION_VIEW).setDataAndType(save.saved, save.mime).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        val opened = !save.name.endsWith(".apk", true) && runCatching { context.startActivity(look) }.isSuccess
        if (!opened) runCatching { context.startActivity(Intent(DownloadManager.ACTION_VIEW_DOWNLOADS)) }
    }
}

fun megabytes(bytes: Long) = when {
    bytes < 1_000 -> "$bytes bytes"
    bytes < 1_000_000 -> "${bytes / 1_000} KB"
    else -> "%.1f MB".format(bytes / 1_000_000.0)
}

private val NAMED = Regex("""[^\s`'"<>|*?:]*[^\s`'"<>|*?:/]\.([A-Za-z0-9]{1,8})(:\d+(:\d+)?)?""")
private val KINDS = (
    "md txt pdf csv tsv json toml yaml yml xml html css scss js jsx mjs ts tsx rs py rb go java kt kts swift c h cc cpp hpp sh sql lock log " +
        "png jpg jpeg gif webp svg ico mp3 wav mp4 mov webm zip gz tgz tar apk aab dmg ipa ttf otf docx xlsx pptx"
    ).split(' ').toSet()

/** The file of the project that a piece of code names, if it looks like one. */
fun fileNamed(code: String, project: String): String? {
    val kind = NAMED.matchEntire(code)?.groupValues?.get(1)?.lowercase() ?: return null
    val path = code.replace(Regex(""":\d+(:\d+)?$"""), "").removePrefix("$project/").removePrefix("./")
    if (kind !in KINDS || path.startsWith("/") || path.startsWith("~") || ".." in path.split('/')) return null
    return path
}
