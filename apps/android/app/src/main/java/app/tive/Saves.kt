package app.tive

import android.app.DownloadManager
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.provider.MediaStore
import android.webkit.MimeTypeMap
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.content.FileProvider
import java.io.File
import java.io.IOException
import java.io.OutputStream
import java.net.HttpURLConnection
import java.net.URL
import kotlin.coroutines.coroutineContext
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive

/** Something of the computer: a file, or one in an archive; or a picture of a chat, which is nowhere but here. */
data class Thing(val path: String, val entry: String? = null, val blob: String? = null, val called: String? = null) {
    val name get() = plain(called ?: (entry ?: path).substringAfterLast('/').substringAfterLast('\\'), 120).ifEmpty { "File" }
}

fun mimeOf(name: String) =
    MimeTypeMap.getSingleton().getMimeTypeFromExtension(name.substringAfterLast('.', "").lowercase()) ?: "application/octet-stream"

/** Said to whoever wanted it. */
class Unreadable(why: String) : Exception(why)

/** A file of the computer on its way to Downloads. */
class Save(val thing: Thing) {
    val name = thing.name
    val mime = mimeOf(name)
    var got by mutableLongStateOf(0L)
    var size by mutableLongStateOf(0L)

    /** Where it is, once all of it is there. */
    var saved by mutableStateOf<Uri?>(null)
    var job: Job? = null
}

/** A lost connection loses nothing: it goes on from where it was. */
class Saves(private val context: Context, private val store: Store) {
    val all = mutableStateMapOf<Thing, Save>()
    private val resolver get() = context.contentResolver
    private val scope = MainScope()

    fun of(thing: Thing) = all[thing]

    fun start(thing: Thing) {
        if (Build.VERSION.SDK_INT < 29) {
            store.toast = "Saving files of your computer needs Android 10"
            return
        }
        if (all[thing]?.let { it.saved == null } == true) return
        val save = Save(thing)
        all[thing] = save
        save.job = scope.launch {
            var place: Uri? = null
            val done = runCatching {
                val about = ContentValues().apply {
                    put(MediaStore.Downloads.DISPLAY_NAME, save.name)
                    put(MediaStore.Downloads.MIME_TYPE, save.mime)
                    put(MediaStore.Downloads.IS_PENDING, 1)
                }
                withContext(Dispatchers.IO) {
                    place = resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, about) ?: throw Unreadable("there may be no room for it")
                    // From the start again: what was written before is of a file that has changed since.
                    get(thing, { resolver.openOutputStream(place!!, "wt") ?: throw Unreadable("there may be no room for it") }) { got, size ->
                        save.got = got
                        save.size = size
                    }
                    resolver.update(place!!, ContentValues().apply { put(MediaStore.Downloads.IS_PENDING, 0) }, null, null)
                }
            }
            val why = done.exceptionOrNull()
            if (why == null) {
                save.saved = place
                store.toast = "Saved ${save.name} to Downloads"
                store.feel(Feel.Yes)
                return@launch
            }
            place?.let { runCatching { resolver.delete(it, null, null) } }
            all.remove(thing, save)
            if (why is kotlinx.coroutines.CancellationException) throw why
            store.toast = "Could not save ${save.name}: ${why.message}"
            store.feel(Feel.No)
        }
    }

    /** All of it, however often the connection is lost on the way. Off the main thread. */
    private suspend fun get(thing: Thing, open: () -> OutputStream, onMore: (Long, Long) -> Unit) {
        thing.blob?.let { blob ->
            val bytes = store.bytes(blob) ?: throw Unreadable("it is not there any more")
            open().use { it.write(bytes) }
            return onMore(bytes.size.toLong(), bytes.size.toLong())
        }
        var out = open()
        var got = 0L
        var tag: String? = null
        var failed = 0
        try {
            while (true) {
                coroutineContext.ensureActive()
                val before = got
                try {
                    val address = store.address(thing) ?: throw IOException()
                    val asked = URL(address).openConnection() as HttpURLConnection
                    asked.connectTimeout = 15_000
                    asked.readTimeout = 40_000
                    if (got > 0) {
                        asked.setRequestProperty("Range", "bytes=$got-")
                        tag?.let { asked.setRequestProperty("If-Range", it) }
                    }
                    try {
                        val code = asked.responseCode
                        if (code == 404) throw Unreadable(reason(asked))
                        if (code != 200 && code != 206) throw IOException()
                        if (code == 200 && got > 0) {
                            out.close()
                            out = open()
                            got = 0
                        }
                        tag = asked.getHeaderField("ETag")
                        val size = got + asked.contentLengthLong
                        asked.inputStream.use { from ->
                            val piece = ByteArray(64 shl 10)
                            var told = 0L
                            while (true) {
                                coroutineContext.ensureActive()
                                val read = from.read(piece)
                                if (read < 0) break
                                out.write(piece, 0, read)
                                got += read
                                if (got - told > (256 shl 10) || got == size) {
                                    told = got
                                    onMore(got, size)
                                }
                            }
                        }
                        if (got < size) throw IOException()
                        return onMore(got, size)
                    } finally {
                        asked.disconnect()
                    }
                } catch (lost: IOException) {
                    // Away for a while is no reason to give up, but no answer at all is.
                    failed = if (got > before || !store.connected) 0 else failed + 1
                    if (failed > 4) throw Unreadable("your computer does not send it. Is Tive up to date there?")
                    delay(700)
                }
            }
        } finally {
            runCatching { out.close() }
        }
    }

    private fun reason(asked: HttpURLConnection) = runCatching {
        json.parseToJsonElement(asked.errorStream.bufferedReader().readText()).jsonObject["error"]!!.jsonPrimitive.content
    }.getOrDefault("it could not be read")

    /** A copy for a moment, for other apps and for what cannot be shown from afar. */
    suspend fun copy(thing: Thing, onMore: (Long, Long) -> Unit = { _, _ -> }): File = withContext(Dispatchers.IO) {
        val folder = File(context.cacheDir, "looked/${Integer.toHexString(thing.hashCode())}")
        val file = File(folder, thing.name.replace(Regex("""[/\\:*?"<>|]"""), "_"))
        // Nothing stays for longer than a day.
        folder.parentFile?.listFiles().orEmpty().filter { System.currentTimeMillis() - it.lastModified() > 86_400_000 }.forEach { it.deleteRecursively() }
        folder.mkdirs()
        val partial = File(folder, "part")
        get(thing, { partial.outputStream() }, onMore)
        partial.renameTo(file)
        folder.setLastModified(System.currentTimeMillis())
        file
    }

    /** To another app: to `send` it to someone, or to open it there. */
    fun hand(activity: Context, thing: Thing, send: Boolean) {
        store.toast = "Getting ${thing.name}…"
        scope.launch {
            val file = runCatching { copy(thing) }.getOrElse {
                store.toast = "Could not get ${thing.name}: ${it.message}"
                return@launch
            }
            store.toast = null
            val uri = FileProvider.getUriForFile(context, "${context.packageName}.files", file)
            val mime = mimeOf(thing.name)
            val intent = if (send) Intent(Intent.ACTION_SEND).setType(mime).putExtra(Intent.EXTRA_STREAM, uri) else Intent(Intent.ACTION_VIEW).setDataAndType(uri, mime)
            intent.clipData = android.content.ClipData.newRawUri(null, uri)
            intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            runCatching { activity.startActivity(Intent.createChooser(intent, null).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)) }
                .onFailure { store.toast = "No app here can open it" }
        }
    }

    fun cancel(save: Save) {
        save.job?.cancel()
        all.remove(save.thing, save)
    }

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
    bytes < 1_000_000_000 -> "%.1f MB".format(bytes / 1_000_000.0)
    else -> "%.2f GB".format(bytes / 1_000_000_000.0)
}

private val NAMED = Regex("""(?:[A-Za-z]:\\)?[^\s`'"<>|*?:]*[^\s`'"<>|*?:/]\.([A-Za-z0-9]{1,8})(:\d+(:\d+)?)?""")
private val KINDS = (
    "md txt pdf csv tsv json jsonl toml yaml yml xml html css scss js jsx mjs ts tsx rs py rb go java kt kts swift c h cc cpp hpp sh sql lock log " +
        "png jpg jpeg gif webp svg ico bmp tiff heic avif mp3 wav m4a flac ogg mp4 mov m4v webm mkv zip gz tgz tar apk aab dmg ipa ttf otf docx xlsx pptx " +
        "sqlite sqlite3 db"
    ).split(' ').toSet()

/** The file that a piece of code names, if it looks like one: in the project, or anywhere by its whole path. */
fun fileNamed(code: String, project: String): String? {
    val kind = NAMED.matchEntire(code)?.groupValues?.get(1)?.lowercase() ?: return null
    val path = code.replace(Regex(""":\d+(:\d+)?$"""), "").removePrefix("$project/").removePrefix("./")
    if (kind !in KINDS || ".." in path.split('/') || path.startsWith("//")) return null
    return path
}

/** The file that a link of an answer leads to, if it is one of the computer and not of the web. */
fun fileLinked(link: String, project: String): String? {
    val path = link.removePrefix("file://")
    if ("://" in path || path.startsWith("#") || path.startsWith("mailto:")) return null
    val plain = runCatching { java.net.URLDecoder.decode(path.substringBefore('#').replace("+", "%2B"), "UTF-8") }.getOrDefault(path)
    return fileNamed(plain.replace(' ', '\u00a0'), project)?.replace('\u00a0', ' ')
}

/** Whether a path says itself where it is, wherever the project may be. */
fun isWhole(path: String) = path.startsWith("/") || path.startsWith("~/") || Regex("""[A-Za-z]:[\\/].*""").matches(path)
