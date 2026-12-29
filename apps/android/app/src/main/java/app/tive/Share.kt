package app.tive

import android.Manifest
import android.content.ContentUris
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ShortcutInfo
import android.content.pm.ShortcutManager
import android.graphics.Bitmap
import android.graphics.drawable.Icon
import android.net.Uri
import android.os.Build
import android.provider.MediaStore
import android.util.Size
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** Puts what another app shared into the message of a chat; null is a new one. */
fun Store.share(intent: Intent, sid: String?, folder: String? = null) {
    val before = open
    if (sid == null) newChat(folder) else open(sid)
    // Many apps give the name of a page as the subject of its address.
    val said = intent.getStringExtra(Intent.EXTRA_TEXT).orEmpty()
    val about = intent.getStringExtra(Intent.EXTRA_SUBJECT)?.takeIf { it.isNotBlank() && it !in said && said.startsWith("http") }
    handed = Handed(listOfNotNull(about, said).joinToString("\n"), sid, before)
    val store = this
    picking.launch { for (uri in intent.files()) add(context, store, uri) }
}

/** Where something that another app shared is to go. */
@Composable
fun ShareSheet(store: Store, intent: Intent, close: () -> Unit) {
    var query by remember { mutableStateOf("") }
    val files = remember(intent) { intent.files() }
    val text = intent.getStringExtra(Intent.EXTRA_TEXT).orEmpty().trim()
    val what = listOfNotNull(
        if (files.size == 1) "1 file" else if (files.size > 1) "${files.size} files" else null, text.takeIf { it.isNotEmpty() }?.let { plain(it.replace("\n", " "), 90) },
    ).joinToString(", ")
    fun go(sid: String?) {
        close()
        store.share(intent, sid)
    }
    val chats = store.sessions.filter { it.by == null && !it.isDraft && !it.archived && query.trim().lowercase().let { word -> word in it.title.lowercase() || word in projectName(it.folder).lowercase() } }
        .sortedByDescending { if (it.sid == store.open) Double.MAX_VALUE else it.mtime }.take(40)
    Column(Modifier.fillMaxHeight(0.8f).padding(horizontal = 8.dp)) {
        SheetTitle("Add to a message")
        if (what.isNotEmpty()) Txt(what, Modifier.padding(start = 14.dp, end = 14.dp, bottom = 8.dp), size = 14.sp, color = colors.muted, lines = 2)
        Search(query, Modifier.padding(6.dp)) { query = it }
        LazyColumn {
            if (query.isBlank()) item { Option("New chat", projectName(store.meta.folder.ifEmpty { store.defaultCwd }), "compose") { go(null) } }
            items(chats, { it.sid }) { chat ->
                Row(
                    Modifier.fillMaxWidth().press { go(chat.sid) }.padding(horizontal = 14.dp, vertical = 9.dp), Arrangement.spacedBy(13.dp), Alignment.CenterVertically,
                ) {
                    ProjectTile(chat.folder, store.prefs)
                    Txt(chat.title, Modifier.weight(1f), size = 16.sp, lines = 1)
                    Txt(if (chat.sid == store.open) "open" else ago(chat.mtime), size = 12.5.sp, color = colors.faint)
                }
            }
        }
    }
}

private var offered = emptyList<String>()

/** The chats used last, for the sheet with which the system shares things. */
fun offerChats(context: Context, all: List<Session>) {
    val latest = all.filter { it.by == null && !it.isDraft && !it.archived }.sortedByDescending { it.mtime }.take(4)
    val now = latest.map { it.sid + it.title }
    if (now == offered) return
    offered = now
    val manager = context.getSystemService(ShortcutManager::class.java) ?: return
    // What a locked Tive says is only for who unlocks it.
    val isLocked = (context.applicationContext as TiveApp).let { it.store.prefs.lock }
    if (isLocked) return manager.removeAllDynamicShortcuts()
    val shortcuts = latest.mapIndexed { ix, chat ->
        ShortcutInfo.Builder(context, chat.sid).setShortLabel(chat.title.take(40)).setRank(ix)
            .setIcon(Icon.createWithResource(context, R.mipmap.ic_launcher)).setCategories(setOf("app.tive.CHAT"))
            .setIntent(Intent(context, MainActivity::class.java).setAction(Intent.ACTION_MAIN).putExtra("sid", chat.sid)).build()
    }
    // The system allows only so many changes in the background.
    runCatching { manager.dynamicShortcuts = shortcuts }
}

private fun mayLook(context: Context): Boolean {
    fun has(what: String) = context.checkSelfPermission(what) == PackageManager.PERMISSION_GRANTED
    return when {
        Build.VERSION.SDK_INT >= 34 -> has(Manifest.permission.READ_MEDIA_IMAGES) || has(Manifest.permission.READ_MEDIA_VISUAL_USER_SELECTED)
        Build.VERSION.SDK_INT >= 33 -> has(Manifest.permission.READ_MEDIA_IMAGES)
        else -> has(Manifest.permission.READ_EXTERNAL_STORAGE)
    }
}

private fun latest(context: Context): List<Uri> = runCatching {
    val all = MediaStore.Images.Media.EXTERNAL_CONTENT_URI
    context.contentResolver.query(all, arrayOf(MediaStore.Images.Media._ID), null, null, "${MediaStore.Images.Media.DATE_ADDED} DESC")?.use { found ->
        buildList { while (size < 16 && found.moveToNext()) add(ContentUris.withAppendedId(all, found.getLong(0))) }
    }
}.getOrNull().orEmpty()

private fun small(context: Context, uri: Uri): Bitmap? = runCatching {
    if (Build.VERSION.SDK_INT >= 29) context.contentResolver.loadThumbnail(uri, Size(240, 240), null)
    else @Suppress("DEPRECATION") MediaStore.Images.Thumbnails.getThumbnail(context.contentResolver, ContentUris.parseId(uri), MediaStore.Images.Thumbnails.MINI_KIND, null)
}.getOrNull()

/** The latest pictures and screenshots, one tap away, for whoever allowed that. */
@Composable
fun Recents(store: Store, close: () -> Unit) {
    val context = LocalContext.current
    var may by remember { mutableStateOf(mayLook(context)) }
    var all by remember { mutableStateOf(emptyList<Uri>()) }
    LaunchedEffect(may) { if (may) all = withContext(Dispatchers.IO) { latest(context) } }
    val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {
        may = mayLook(context)
        if (!may) store.toast = "Allow photos for Tive in your phone's settings, or tap Photos"
    }
    if (!may) return Option("Show my latest pictures here", "Screenshots too. They stay on this phone until you tap one.", "image") {
        ask.launch(
            when {
                Build.VERSION.SDK_INT >= 34 -> arrayOf(Manifest.permission.READ_MEDIA_IMAGES, Manifest.permission.READ_MEDIA_VISUAL_USER_SELECTED)
                Build.VERSION.SDK_INT >= 33 -> arrayOf(Manifest.permission.READ_MEDIA_IMAGES)
                else -> arrayOf(Manifest.permission.READ_EXTERNAL_STORAGE)
            },
        )
    }
    if (all.isEmpty()) return
    LazyRow(Modifier.fillMaxWidth().padding(vertical = 6.dp), contentPadding = PaddingValues(horizontal = 6.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        items(all, { it.toString() }) { uri ->
            val picture by produceState<Bitmap?>(null, uri) { value = withContext(Dispatchers.IO) { small(context, uri) } }
            Box(
                Modifier.size(84.dp).tap(label = "Add this picture") {
                    close()
                    picking.launch { add(context.applicationContext, store, uri) }
                }.clip(RoundedCornerShape(16.dp)).background(colors.raised),
            ) { picture?.let { Image(it.asImageBitmap(), null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop) } }
        }
    }
}
