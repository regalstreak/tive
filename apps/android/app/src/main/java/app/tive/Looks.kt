package app.tive

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.em
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonPrimitive

private fun solid(color: Int) = Color(color or (0xff shl 24))

/** What the text of terminals looks like on this phone, and what it is written with. */
@Composable
fun TerminalTextSheet(store: Store) {
    val context = LocalContext.current
    val prefs = store.prefs
    var fonts by remember { mutableStateOf(terminalFonts(context)) }
    val bring = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) picking.launch {
            val name = withContext(Dispatchers.IO) { runCatching { bringFont(context, uri) }.getOrNull() }
            if (name == null) store.toast = "That is no font that a phone can read" else {
                fonts = terminalFonts(context)
                prefs.terminalFont = name
            }
        }
    }
    val look = if (colors.dark) store.lookDark else store.lookLight
    val back = look?.let { solid(it.background) } ?: colors.code
    val ink = look?.let { solid(it.foreground) } ?: colors.text
    Column(Modifier.verticalScroll(rememberScrollState()).padding(horizontal = 8.dp)) {
        SheetTitle("Text in terminals")
        val face = remember(prefs.terminalFont, prefs.terminalWeight) { FontFamily(android.graphics.Typeface.create(terminalFont(context, prefs.terminalFont), prefs.terminalWeight.toInt(), false)) }
        // As it will be.
        val sample = androidx.compose.ui.text.buildAnnotatedString {
            pushStyle(androidx.compose.ui.text.SpanStyle(letterSpacing = prefs.terminalSpacing.sp))
            append("$ cargo test\nrunning 12 tests\n0O 1lI {} => ok ")
        }
        Box(Modifier.padding(6.dp).fillMaxWidth().clip(RoundedCornerShape(14.dp)).background(back).padding(14.dp)) {
            Row(verticalAlignment = Alignment.Bottom) {
                Txt(sample, size = prefs.terminalText.sp, family = face, color = ink, height = prefs.terminalLine.em)
                CursorMark(prefs.terminalCursor, prefs.terminalBlinks, prefs.terminalText, look?.let { solid(it.cursor) } ?: colors.accent)
            }
        }
        @Composable
        fun step(title: String, value: String, less: () -> Unit, more: () -> Unit) = Row(Modifier.padding(start = 14.dp).heightIn(min = 52.dp), verticalAlignment = Alignment.CenterVertically) {
            Txt(title, Modifier.weight(1f), size = 16.sp)
            RoundButton("minimize", "$title, less", size = 36.dp, glyph = 15.dp, lit = Lit.Quiet, onTap = less)
            Txt(value, Modifier.widthIn(min = 42.dp), size = 15.sp, color = colors.soft, align = androidx.compose.ui.text.style.TextAlign.Center)
            RoundButton("plus", "$title, more", size = 36.dp, glyph = 15.dp, lit = Lit.Quiet, onTap = more)
        }
        fun sized(by: Float) { prefs.terminalText = (prefs.terminalText + by).coerceIn(7f, 24f) }
        step("Size", prefs.terminalText.toString().removeSuffix(".0"), { sized(-0.5f) }) { sized(0.5f) }
        step("Between lines", "%.2f".format(prefs.terminalLine), { prefs.terminalLine -= 0.06f }) { prefs.terminalLine += 0.06f }
        step("Between letters", "%.1f".format(prefs.terminalSpacing), { prefs.terminalSpacing -= 0.2f }) { prefs.terminalSpacing += 0.2f }
        val weights = listOf(300f, 400f, 500f, 700f)
        Column(Modifier.padding(horizontal = 14.dp, vertical = 8.dp), Arrangement.spacedBy(8.dp)) {
            Txt("Weight", size = 16.sp)
            Choices(listOf("Light", "Usual", "Medium", "Bold"), weights.indexOf(prefs.terminalWeight).coerceAtLeast(0)) { prefs.terminalWeight = weights[it] }
        }
        val shapes = listOf("", "block", "beam", "line")
        Column(Modifier.padding(horizontal = 14.dp, vertical = 8.dp), Arrangement.spacedBy(8.dp)) {
            Txt("Cursor", size = 16.sp)
            Choices(listOf("As it asks", "Block", "Beam", "Line"), shapes.indexOf(prefs.terminalCursor).coerceAtLeast(0)) { prefs.terminalCursor = shapes[it] }
        }
        step("Thickness of a beam", "%.1f".format(prefs.terminalThick), { prefs.terminalThick -= 0.5f }) { prefs.terminalThick += 0.5f }
        Row(Modifier.padding(start = 14.dp, end = 8.dp).heightIn(min = 52.dp), verticalAlignment = Alignment.CenterVertically) {
            Txt("The cursor blinks", Modifier.weight(1f), size = 16.sp)
            Toggle(prefs.terminalBlinks, "The cursor blinks") { prefs.terminalBlinks = it }
        }
        val clear = listOf(1f, 3f, 4.5f, 7f)
        Column(Modifier.padding(horizontal = 14.dp, vertical = 8.dp), Arrangement.spacedBy(8.dp)) {
            Txt("Colours that programs choose", size = 16.sp)
            Choices(listOf("As they are", "Readable", "Clear", "Strong"), clear.indexOf(prefs.terminalContrast).coerceAtLeast(0)) { prefs.terminalContrast = clear[it] }
        }
        Row(Modifier.padding(start = 14.dp, end = 8.dp).heightIn(min = 52.dp), verticalAlignment = Alignment.CenterVertically) {
            Txt("Ligatures, if the font has some", Modifier.weight(1f), size = 16.sp)
            Toggle(prefs.terminalLigatures, "Ligatures") { prefs.terminalLigatures = it }
        }
        Heading("Font")
        fonts.forEach { (id, name) ->
            Row(verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.weight(1f)) { Option(name, chosen = prefs.terminalFont == id) { prefs.terminalFont = id } }
                if (java.io.File(fontFolder(context), id).isFile) RoundButton("trash", "Remove $name", size = 36.dp, glyph = 15.dp, color = colors.faint) {
                    java.io.File(fontFolder(context), id).delete()
                    if (prefs.terminalFont == id) prefs.terminalFont = ""
                    fonts = terminalFonts(context)
                }
            }
        }
        Option("Bring a font", "A .ttf or .otf file, best one whose letters are all as wide", "plus") { bring.launch(arrayOf("*/*")) }
    }
}

@Composable
private fun CursorMark(shape: String, blinks: Boolean, size: Float, color: Color) {
    var shown by remember { mutableStateOf(true) }
    LaunchedEffect(blinks) {
        shown = true
        while (blinks) {
            kotlinx.coroutines.delay(560)
            shown = !shown
        }
    }
    val (wide, high) = when (shape) { "beam" -> 2.dp to (size * 1.3f).dp; "line" -> (size * 0.6f).dp to 2.dp; else -> (size * 0.6f).dp to (size * 1.3f).dp }
    Box(Modifier.size(wide, high).background(if (shown) color else Color.Transparent))
}

/** Keeps a copy of a font file, if it is one. */
private fun bringFont(context: android.content.Context, uri: android.net.Uri): String? {
    val name = context.contentResolver.query(uri, arrayOf(android.provider.OpenableColumns.DISPLAY_NAME), null, null, null)
        ?.use { if (it.moveToFirst()) it.getString(0) else null }?.substringAfterLast('/') ?: return null
    if (name.substringAfterLast('.').lowercase() !in listOf("ttf", "otf", "ttc")) return null
    val file = java.io.File(fontFolder(context), name)
    context.contentResolver.openInputStream(uri)?.use { from -> file.outputStream().use { from.copyTo(it) } } ?: return null
    // One that cannot be read becomes the usual font without a word.
    val read = runCatching { android.graphics.Typeface.Builder(file).build() }.getOrNull()
    if (read == null) file.delete()
    return name.takeIf { read != null }
}

/** Colors for terminals. They are the same on all devices. */
@Composable
fun LooksSheet(store: Store, dark: Boolean, close: () -> Unit) {
    LaunchedEffect(Unit) { store.request("looks") }
    var query by remember { mutableStateOf("") }
    val used = if (dark) store.lookDark else store.lookLight
    fun use(name: String?) {
        store.request("look_use", "name" to (name?.let(::JsonPrimitive) ?: JsonNull), "dark" to JsonPrimitive(dark))
        close()
    }
    val context = LocalContext.current
    val bring = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) picking.launch {
            val file = attach(context, uri)
            if (file == null || !file.isText) store.toast = "That is no theme" else {
                store.request("look_import", "name" to JsonPrimitive(file.name), "text" to JsonPrimitive(file.data))
            }
        }
    }
    Column(Modifier.fillMaxHeight(0.8f).padding(horizontal = 8.dp)) {
        SheetTitle(if (dark) "Terminal in the dark" else "Terminal in the light")
        Search(query, Modifier.padding(6.dp), "Search themes") { query = it }
        val all = store.looks
        if (all == null) return@Column Box(Modifier.fillMaxWidth().padding(32.dp), Alignment.Center) { Working() }
        val found = remember(all, query) { all.filter { it.isDark == dark && query.lowercase() in it.name.lowercase() } }
        LazyColumn {
            if (query.isBlank()) item { Option("Bring a theme", "A file of Ghostty, iTerm or VS Code", "plus") { bring.launch(arrayOf("*/*")) } }
            if (query.isBlank()) item { Option("Tive", "The usual colours", chosen = used == null) { use(null) } }
            items(found, { it.name }) { look ->
                Row(
                    Modifier.fillMaxWidth().press { use(look.name) }.padding(horizontal = 14.dp, vertical = 8.dp),
                    Arrangement.spacedBy(13.dp), Alignment.CenterVertically,
                ) {
                    Row(
                        Modifier.clip(RoundedCornerShape(9.dp)).background(solid(look.background)).padding(horizontal = 9.dp, vertical = 10.dp),
                        Arrangement.spacedBy(4.dp),
                    ) { (1..6).forEach { Box(Modifier.size(9.dp).clip(CircleShape).background(solid(look.ansi.getOrElse(it) { 0 }))) } }
                    Txt(look.name, Modifier.weight(1f), size = 16.sp, lines = 1)
                    if (used?.name == look.name) Icon("check", size = 20.dp, color = colors.accent)
                }
            }
        }
    }
}
