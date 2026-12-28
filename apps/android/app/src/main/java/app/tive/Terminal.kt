package app.tive

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Typeface
import android.text.InputType
import android.view.GestureDetector
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.View
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager
import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonPrimitive

// The same as in the Mac app's `terminal.rs`.
private val DARK = longArrayOf(
    0xff3a3a3f, 0xffff7b7b, 0xff5fd38d, 0xfff2c55c, 0xff6ea8ff, 0xffc792ea, 0xff5ccfe6, 0xffd0d0d6,
    0xff6b6b73, 0xffff9a9a, 0xff86e3aa, 0xffffd98a, 0xff94c0ff, 0xffdab0f5, 0xff8ae0f0, 0xffffffff,
)
private val LIGHT = longArrayOf(
    0xff1d1d1f, 0xffc4343a, 0xff1a7f45, 0xff946200, 0xff0a5fd6, 0xff8a3fc0, 0xff0b7a8a, 0xff8a8a90,
    0xff5a5a60, 0xffd9484e, 0xff23945a, 0xffa87300, 0xff2f7bea, 0xff9f58d2, 0xff18909f, 0xff3a3a3f,
)

/** Draws the screen the core keeps, and takes what a keyboard types letter by letter. */
@SuppressLint("ViewConstructor")
private class TerminalView(context: Context) : View(context) {
    var screen: Screen? = null
    var dark = true
    var ink = 0
    var paper = 0
    var accent = 0
    var onSize: (Int, Int) -> Unit = { _, _ -> }
    var onText: (String) -> Unit = {}
    var onKey: (String) -> Unit = {}
    var onScroll: (Int) -> Unit = {}

    private val density = resources.displayMetrics.density
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.SUBPIXEL_TEXT_FLAG).apply {
        typeface = Typeface.MONOSPACE
        textSize = 12.5f * resources.displayMetrics.scaledDensity
    }
    private val cell = paint.measureText("m")
    private val line = 1.32f * paint.textSize
    private val edge = 12 * density
    private var scrolled = 0f

    private val gestures = GestureDetector(context, object : GestureDetector.SimpleOnGestureListener() {
        override fun onDown(e: MotionEvent) = true

        override fun onSingleTapUp(e: MotionEvent): Boolean {
            type()
            return true
        }

        override fun onScroll(e1: MotionEvent?, e2: MotionEvent, dx: Float, dy: Float): Boolean {
            if (kotlin.math.abs(dy) < kotlin.math.abs(dx) && scrolled == 0f) return false
            parent.requestDisallowInterceptTouchEvent(true)
            scrolled -= dy / line
            val whole = scrolled.toInt()
            if (whole != 0) onScroll(whole)
            scrolled -= whole
            return true
        }
    })

    init {
        isFocusable = true
        isFocusableInTouchMode = true
        contentDescription = "Terminal"
    }

    /** For those who hear rather than see it. */
    override fun onInitializeAccessibilityNodeInfo(info: android.view.accessibility.AccessibilityNodeInfo) {
        super.onInitializeAccessibilityNodeInfo(info)
        info.text = heard()
    }

    var heard: () -> String = { "" }

    fun type() {
        requestFocus()
        context.getSystemService(InputMethodManager::class.java).showSoftInput(this, 0)
    }

    @SuppressLint("ClickableViewAccessibility")
    override fun onTouchEvent(event: MotionEvent) = gestures.onTouchEvent(event) || super.onTouchEvent(event)

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) =
        onSize(((w - 2 * edge) / cell).toInt().coerceAtLeast(8), (h / line).toInt().coerceAtLeast(2))

    private fun color(number: Int) = when {
        number == -1 -> ink
        number == -2 -> paper
        number < 16 -> (if (dark) DARK else LIGHT)[number].toInt()
        else -> number or (0xff shl 24)
    }

    override fun onDraw(canvas: Canvas) {
        val screen = screen ?: return
        fun x(column: Int) = edge + column * cell
        // Another device may have made it larger than there is room for.
        for ((at, from, to, color) in screen.fills) {
            paint.color = color(color)
            canvas.drawRect(x(from), at * line, x(to), (at + 1) * line, paint)
        }
        screen.cursor?.let { (at, column, shape) ->
            paint.color = accent
            if (!hasFocus()) paint.alpha = 110
            val top = at * line
            when (shape) {
                1 -> canvas.drawRect(x(column), top, x(column) + 2 * density, top + line, paint)
                2 -> canvas.drawRect(x(column), top + line - 2 * density, x(column + 1), top + line, paint)
                else -> canvas.drawRect(x(column), top, x(column + 1), top + line, paint)
            }
        }
        val up = (line - (paint.descent() - paint.ascent())) / 2 - paint.ascent()
        for ((at, column, text, ink, looks) in screen.runs) {
            val bits = looks.jsonPrimitive.int
            paint.color = color(ink.jsonPrimitive.int)
            if (bits and 8 != 0) paint.alpha = 150
            paint.isFakeBoldText = bits and 1 != 0
            paint.textSkewX = if (bits and 2 != 0) -0.2f else 0f
            paint.isUnderlineText = bits and 4 != 0
            canvas.drawText(text.jsonPrimitive.content, x(column.jsonPrimitive.int), at.jsonPrimitive.int * line + up, paint)
        }
        paint.isFakeBoldText = false
        paint.textSkewX = 0f
        paint.isUnderlineText = false
    }

    override fun onFocusChanged(gainFocus: Boolean, direction: Int, previouslyFocusedRect: android.graphics.Rect?) {
        super.onFocusChanged(gainFocus, direction, previouslyFocusedRect)
        invalidate()
    }

    override fun onCheckIsTextEditor() = true

    override fun onCreateInputConnection(attributes: EditorInfo): InputConnection {
        // Nothing to suggest, correct or learn from.
        attributes.inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD or
            InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
        attributes.imeOptions = EditorInfo.IME_FLAG_NO_FULLSCREEN or EditorInfo.IME_FLAG_NO_EXTRACT_UI or
            EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING or EditorInfo.IME_ACTION_NONE
        return object : BaseInputConnection(this, false) {
            /** What a keyboard is still making up its mind about, and was sent already. */
            private var composing = ""

            private fun change(text: String) {
                val same = composing.commonPrefixWith(text).length
                repeat(composing.length - same) { onKey("backspace") }
                if (text.length > same) typed(text.substring(same))
            }

            private fun typed(text: String) = text.split('\n').forEachIndexed { ix, part ->
                if (ix > 0) onKey("enter")
                if (part.isNotEmpty()) onText(part)
            }

            override fun setComposingText(text: CharSequence, position: Int): Boolean {
                change(text.toString())
                composing = text.toString()
                return true
            }

            override fun commitText(text: CharSequence, position: Int): Boolean {
                change(text.toString())
                composing = ""
                return true
            }

            override fun finishComposingText(): Boolean {
                composing = ""
                return true
            }

            override fun deleteSurroundingText(before: Int, after: Int): Boolean {
                repeat(before.coerceAtLeast(if (after == 0) 1 else 0)) { onKey("backspace") }
                return true
            }

            override fun sendKeyEvent(event: KeyEvent) = event.action != KeyEvent.ACTION_DOWN || press(event)
        }
    }

    override fun onKeyDown(code: Int, event: KeyEvent) = press(event) || super.onKeyDown(code, event)

    /** Also a real keyboard, with its Control. */
    var onPress: (String, String?, KeyEvent) -> Unit = { _, _, _ -> }

    private fun press(event: KeyEvent): Boolean {
        val name = when (event.keyCode) {
            KeyEvent.KEYCODE_DEL -> "backspace"
            KeyEvent.KEYCODE_FORWARD_DEL -> "delete"
            KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER -> "enter"
            KeyEvent.KEYCODE_TAB -> "tab"
            KeyEvent.KEYCODE_ESCAPE -> "escape"
            KeyEvent.KEYCODE_DPAD_UP -> "up"
            KeyEvent.KEYCODE_DPAD_DOWN -> "down"
            KeyEvent.KEYCODE_DPAD_LEFT -> "left"
            KeyEvent.KEYCODE_DPAD_RIGHT -> "right"
            KeyEvent.KEYCODE_MOVE_HOME -> "home"
            KeyEvent.KEYCODE_MOVE_END -> "end"
            KeyEvent.KEYCODE_PAGE_UP -> "pageup"
            KeyEvent.KEYCODE_PAGE_DOWN -> "pagedown"
            else -> null
        }
        val letter = event.getUnicodeChar(event.metaState and KeyEvent.META_CTRL_MASK.inv())
        if (name == null && letter == 0) return false
        val text = letter.takeIf { it != 0 }?.let { String(Character.toChars(it)) }
        onPress(name ?: text!!.lowercase(), text.takeIf { name == null }, event)
        return true
    }
}

@Composable
fun TerminalPage(store: Store, nav: Navigator) = Column(Modifier.fillMaxSize()) {
    val shell = store.shell
    var asked by remember(store.meta.cwd) { mutableStateOf(false) }
    // The first terminal of a project starts when someone looks for it.
    LaunchedEffect(shell == null, store.connected, store.open) {
        if (shell == null && store.connected && store.open != null && !asked) {
            asked = true
            store.command("terminal_new")
        }
    }
    var control by remember { mutableStateOf(false) }
    var view by remember { mutableStateOf<TerminalView?>(null) }
    val host = LocalView.current
    DisposableEffect(Unit) {
        onDispose {
            store.terminal("leave")
            // The keyboard would stay, for nobody.
            host.context.getSystemService(InputMethodManager::class.java).hideSoftInputFromWindow(host.windowToken, 0)
        }
    }
    fun key(name: String, text: String? = null, hold: Boolean = control, shift: Boolean = false, alt: Boolean = false) {
        store.terminal(
            "key", "key" to JsonPrimitive(name), "text" to text?.let { JsonPrimitive(it) },
            "control" to JsonPrimitive(hold), "shift" to JsonPrimitive(shift), "alt" to JsonPrimitive(alt),
        )
        control = false
    }

    Row(Modifier.fillMaxWidth().padding(end = 8.dp), verticalAlignment = Alignment.CenterVertically) {
        TabStrip(
            store.ownShells, shell, { it.id }, { it.name ?: if (it.number == 1) "Terminal" else "Terminal ${it.number}" },
            "End this terminal", { store.chosenShell[it.folder] = it.id },
            { one ->
                val own = store.ownShells
                val at = own.indexOf(one)
                (own.getOrNull(at + 1) ?: own.getOrNull(at - 1))?.let { store.chosenShell[it.folder] = it.id }
                store.request("terminal_close", "terminal" to JsonPrimitive(one.id), "undo" to JsonPrimitive(true))
            },
            { store.command("terminal_new") }, Modifier.weight(1f),
        )
    }
    Column(Modifier.weight(1f).background(colors.canvas).navigationBarsPadding().imePadding()) {

    val theme = colors
    val screen = store.screen?.takeIf { it.terminal == shell?.id }
    val id = shell?.id
    // Told again when it shows another one.
    var room by remember { mutableStateOf<Pair<Int, Int>?>(null) }
    LaunchedEffect(id, room) {
        val (columns, lines) = room ?: return@LaunchedEffect
        if (id != null) {
            store.terminal(
                "view", "terminal" to JsonPrimitive(id), "columns" to JsonPrimitive(columns), "lines" to JsonPrimitive(lines),
            )
        }
    }
    fun TerminalView.show(screen: Screen?) {
        this.screen = screen
        dark = theme.dark
        ink = theme.text.toArgb()
        paper = theme.canvas.toArgb()
        accent = theme.accent.toArgb()
        invalidate()
    }
    // One view for all of them, so that the keyboard stays. The one before is a picture that fades.
    val latest = remember { mutableStateOf<Screen?>(null) }
    val before = remember(id) { latest.value }
    val at = remember(id) { bounded(if (before == null) 1f else 0f) }
    LaunchedEffect(id, screen != null) { if (screen != null) at.animateTo(1f, glide()) }
    SideEffect { if (screen != null) latest.value = screen }
    Box(Modifier.weight(1f).fillMaxWidth().padding(top = 4.dp)) {
        if (at.value < 1f && before != null) {
            AndroidView({ TerminalView(it) }, Modifier.fillMaxSize().graphicsLayer { alpha = 1f - at.value; translationX = -14.dp.toPx() * at.value }) {
                it.show(before)
            }
        }
        val moved = Modifier.graphicsLayer { alpha = at.value; translationX = 14.dp.toPx() * (1f - at.value) }
        AndroidView({ TerminalView(it).also { made -> view = made; made.heard = { store.terminalText().trimEnd().takeLast(4000) } } }, Modifier.fillMaxSize().then(moved)) { it ->
            it.show(screen)
            it.onSize = { columns, lines -> room = columns to lines }
            // One letter can go with Ctrl; more are what a keyboard made of a word.
            it.onText = { text -> if (text.length == 1) key(text.lowercase(), text) else store.terminal("key", "key" to JsonPrimitive(""), "text" to JsonPrimitive(text)) }
            it.onKey = { name -> key(name) }
            it.onPress = { name, text, event -> key(name, text, control || event.isCtrlPressed, event.isShiftPressed, event.isAltPressed) }
            it.onScroll = { lines -> store.terminal("scroll", "lines" to JsonPrimitive(lines)) }
        }
        if (id == null) Box(Modifier.fillMaxSize(), Alignment.Center) { Working() }
    }
    val context = LocalContext.current.applicationContext
    val clipboard = context.getSystemService(android.content.ClipboardManager::class.java)
    Row(Modifier.fillMaxWidth().padding(end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
    Row(
        Modifier.weight(1f).horizontalScroll(rememberScrollState()).padding(horizontal = 8.dp, vertical = 7.dp),
        Arrangement.spacedBy(6.dp),
    ) {
        Key("esc") { key("escape") }
        Key("tab") { key("tab") }
        Key("ctrl", control) { control = !control }
        Key("^C") { key("c", hold = true) }
        listOf("left" to "←", "up" to "↑", "down" to "↓", "right" to "→").forEach { (name, sign) -> Key(sign) { key(name) } }
        listOf("/", "-", "|", "~").forEach { sign -> Key(sign) { key(sign, sign) } }
        Key("Paste") {
            val clip = clipboard.primaryClip ?: return@Key
            val item = clip.getItemAt(0)
            val picture = item.uri?.takeIf { clip.description.hasMimeType("image/*") }
            if (picture == null) {
                item.coerceToText(context)?.let { store.terminal("paste", "text" to JsonPrimitive("$it")) }
            } else {
                picking.launch {
                    val file = attach(context, picture)?.takeIf { !it.isText }
                    if (file == null) store.toast = "That picture could not be read"
                    else store.terminal("picture", "mimeType" to JsonPrimitive(file.mime), "data" to JsonPrimitive(file.data))
                }
            }
        }
    }
    // Beside the keys, which scroll, so that it is always there.
    RoundButton("chat", "Add to message", lit = Lit.Quiet) {
        quote("From the terminal:", "", store.terminalText())
        nav.place = null
    }
    }
}
}

@Composable
private fun Key(name: String, on: Boolean = false, onTap: () -> Unit) = Box(
    Modifier.tap(label = name, shrink = 0.92f, onTap = onTap).heightIn(min = 40.dp).widthIn(min = 44.dp)
        .then(RoundedCornerShape(12.dp).let { if (on) Modifier.lit(colors.accent, it) else Modifier.lit(Lit.Quiet, it) }).padding(horizontal = 11.dp),
    Alignment.Center,
) { Txt(name, size = 14.sp, color = if (on) Color.White else colors.soft, weight = FontWeight.Medium) }
