package app.tive

import android.content.ClipData
import android.graphics.BitmapFactory
import android.util.Base64
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.ClipEntry
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonPrimitive

/** Shows a file of the project. */
val LocalOpenFile = staticCompositionLocalOf<(String) -> Unit> { {} }

private fun JsonElement.number() = jsonPrimitive.int

@Composable
private fun rich(block: Block): AnnotatedString {
    val colors = colors
    val context = LocalContext.current
    val store = (context.applicationContext as TiveApp).store
    val openFile = LocalOpenFile.current
    val project = store.meta.cwd.orEmpty()
    return remember(block, colors, project) {
        buildAnnotatedString {
            append(block.text)
            for ((start, end, letters, link) in block.spans) {
                val from = start.number().coerceIn(0, length)
                val to = end.number().coerceIn(from, length)
                val style = letters.jsonPrimitive.contentOrNull.orEmpty()
                addStyle(
                    SpanStyle(
                        fontWeight = if ('b' in style) FontWeight.SemiBold else null,
                        fontStyle = if ('i' in style) FontStyle.Italic else null,
                        fontFamily = if ('c' in style) Mono else null,
                        fontSize = if ('c' in style) 0.9.em else TextUnit.Unspecified,
                        background = if ('c' in style) colors.active.copy(alpha = colors.active.alpha * 0.8f) else Color.Unspecified,
                        textDecoration = if ('s' in style) TextDecoration.LineThrough else null,
                    ),
                    from, to,
                )
                val named = if ('c' in style && link.jsonPrimitive.contentOrNull == null) fileNamed(block.text.substring(from, to), project) else null
                if (named != null) {
                    val blue = TextLinkStyles(SpanStyle(color = colors.accent))
                    addLink(LinkAnnotation.Clickable("file", blue) { openFile(named) }, from, to)
                }
                link.jsonPrimitive.contentOrNull?.let { url ->
                    val said = block.text.substring(from, to)
                    val blue = TextLinkStyles(SpanStyle(color = colors.accent))
                    val file = fileLinked(url, project)
                    addLink(LinkAnnotation.Clickable("link", blue) { if (file != null) openFile(file) else store.follow(context, url, said) }, from, to)
                }
            }
        }
    }
}

/** Text of an answer, in which new words fade in. */
@Composable
private fun Told(
    block: Block, modifier: Modifier = Modifier, size: TextUnit = 16.sp, color: Color = colors.text,
    weight: FontWeight = FontWeight.Normal, height: TextUnit = 1.5.em,
) {
    val fresh = rememberFresh(block.text.length)
    val shown = if (fresh == null) modifier else modifier.then(fresh.modifier(colors.canvas))
    Txt(rich(block), shown, size = size, color = color, weight = weight, height = height, onLayout = { fresh?.layout = it })
}

@Composable
fun BlockView(block: Block, of: String = "") {
    when (block.kind) {
        "p" -> Told(block)
        "h" -> {
            val size = listOf(23, 20, 18, 16)[block.level.coerceIn(1, 4) - 1].sp
            // So that a long answer can be walked by its headings.
            Told(block, Modifier.padding(top = 6.dp).semantics { heading() }, size = size, weight = FontWeight.SemiBold, height = 1.3.em)
        }
        "item" -> Row(Modifier.padding(start = (block.depth * 18).dp)) {
            val marker = Modifier.widthIn(min = 22.dp).padding(end = 6.dp)
            Txt(block.marker, marker, size = 16.sp, color = colors.soft, height = 1.5.em)
            Told(block)
        }
        "quote" -> Row(Modifier.height(IntrinsicSize.Min)) {
            Box(Modifier.width(3.dp).fillMaxHeight().clip(CircleShape).background(colors.active))
            Told(block, Modifier.padding(start = 12.dp), color = colors.soft)
        }
        "code" -> Code(block)
        "table" -> Table(block)
        "picture" -> block.file?.let { Picture((LocalContext.current.applicationContext as TiveApp).store, it, block.text) }
        "sound" -> Song((LocalContext.current.applicationContext as TiveApp).store, of, block.path, block.text)
        "rule" -> Box(Modifier.padding(vertical = 6.dp)) { Rule() }
    }
}

@Composable
fun coloured(text: String, tokens: List<List<JsonElement>>): AnnotatedString {
    val dark = colors.dark
    val comment = colors.faint
    return remember(text, tokens, dark) {
        val light = if (dark) 0.74f else 0.40f
        buildAnnotatedString {
            append(text)
            for ((start, end, letter) in tokens) {
                val color = when (letter.jsonPrimitive.content) {
                    "k" -> Color.hsl(317f, 0.62f, light)
                    "t" -> Color.hsl(180f, 0.48f, light - 0.04f)
                    "f" -> Color.hsl(216f, 0.72f, light)
                    "s" -> Color.hsl(18f, 0.68f, light)
                    "n" -> Color.hsl(43f, 0.62f, light - 0.04f)
                    else -> comment
                }
                val from = start.number().coerceIn(0, length)
                addStyle(SpanStyle(color = color), from, end.number().coerceIn(from, length))
            }
        }
    }
}

@Composable
private fun Code(block: Block) {
    val clipboard = LocalClipboard.current
    val scope = rememberCoroutineScope()
    Card(Modifier.fillMaxWidth()) {
        Row(Modifier.padding(start = 14.dp, end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            Txt(block.language.ifEmpty { "code" }, size = 12.sp, color = colors.faint)
            Gap()
            RoundButton("copy", "Copy code", size = 36.dp, glyph = 15.dp, color = colors.faint) {
                scope.launch { clipboard.setClipEntry(ClipEntry(ClipData.newPlainText("Tive", block.text))) }
            }
        }
        Box(Modifier.horizontalScroll(rememberScrollState()).padding(start = 14.dp, end = 14.dp, bottom = 14.dp)) {
            Txt(coloured(block.text.trimEnd('\n'), block.tokens), size = 13.sp, family = Mono, height = 1.5.em)
        }
    }
}

@Composable
private fun Table(block: Block) = Card {
    Column(Modifier.horizontalScroll(rememberScrollState())) {
        val columns = block.rows.maxOfOrNull { it.size } ?: 0
        val widths = List(columns) { column ->
            (block.rows.maxOf { it.getOrNull(column)?.text?.length ?: 0 } * 8 + 26).coerceIn(60, 220).dp
        }
        val total = widths.fold(0.dp) { sum, width -> sum + width }
        block.rows.forEachIndexed { ix, row ->
            if (ix > 0) Box(Modifier.width(total).height(1.dp).background(colors.hairline))
            Row {
                row.forEachIndexed { column, cell ->
                    val weight = if (ix == 0) FontWeight.SemiBold else FontWeight.Normal
                    val edge = Modifier.width(widths[column]).padding(horizontal = 13.dp, vertical = 9.dp)
                    Txt(rich(cell), edge, size = 14.sp, weight = weight)
                }
            }
        }
    }
}

/** Decoded pictures, newest last, so that a chat scrolled back does not decode them again. */
private val decoded = object : LinkedHashMap<String, ImageBitmap>(6, 0.75f, true) {
    override fun removeEldestEntry(eldest: MutableMap.MutableEntry<String, ImageBitmap>) = size > 6
}

@Composable
fun Picture(store: Store, file: Attached, about: String = "") {
    val data = file.data.ifEmpty { store.pictures[file.blob] }
    // Gone, or damaged.
    var isMissing by remember(file.blob) { mutableStateOf(false) }
    if (isMissing || data == "" || file.isText || !file.mime.startsWith("image")) {
        Row(
            Modifier.lit(Lit.Card, RoundedCornerShape(14.dp)).padding(horizontal = 12.dp, vertical = 9.dp),
            Arrangement.spacedBy(8.dp), Alignment.CenterVertically,
        ) {
            FileIcon(file.name, size = 16.dp)
            Txt(file.name, size = 14.sp, color = colors.soft, lines = 1)
        }
        return
    }
    LaunchedEffect(file.blob, data == null) { if (data == null) store.picture(file.blob) }
    // By blob, or by the data itself when it came inline; only what has a blob is kept.
    val key = file.blob.ifEmpty { data.orEmpty() }
    var image by remember(key) { mutableStateOf(decoded[file.blob]) }
    LaunchedEffect(key, data) {
        if (image != null || data == null) return@LaunchedEffect
        val made = decode(data)
        if (made == null) isMissing = true else {
            if (file.blob.isNotEmpty()) decoded[file.blob] = made
            image = made
        }
    }
    val shape = RoundedCornerShape(18.dp)
    val shown = image
    if (shown == null) {
        Box(Modifier.width(200.dp).height(140.dp).clip(shape).background(colors.raised))
    } else {
        // One that an agent named is a file of the computer; the others are only in the chat.
        val named = file.blob.removePrefix("picture/").takeIf { it != file.blob }?.substringAfter('/')
        val thing = if (named != null) store.thing(named) else Thing("", blob = file.blob, called = file.name.ifBlank { "Picture.png" })
        Image(
            shown, about.ifBlank { "Picture" },
            Modifier.tap(enabled = file.blob.isNotEmpty(), shrink = 0.98f) { store.viewing = Viewing(listOf(thing), 0) }
                .widthIn(max = 280.dp).heightIn(max = 340.dp).clip(shape),
        )
    }
}

/** No larger than it is shown: a screenshot is some 10 MB as it is. */
private suspend fun decode(data: String, most: Int = 1000): ImageBitmap? = withContext(Dispatchers.Default) {
    runCatching {
        val bytes = Base64.decode(data, Base64.DEFAULT)
        val size = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size, size)
        var shrink = 1
        while (maxOf(size.outWidth, size.outHeight) / (shrink * 2) >= most) shrink *= 2
        val options = BitmapFactory.Options().apply { inSampleSize = shrink }
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options)?.asImageBitmap()
    }.getOrNull()
}
