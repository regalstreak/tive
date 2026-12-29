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
import android.view.ScaleGestureDetector
import android.view.View
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import kotlin.math.roundToInt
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
    var look: TerminalLook? = null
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
    }
    private val bold = Paint()

    /** `block`, `beam` or `line`, whatever the program wants, or nothing. */
    var cursor = ""
        set(value) { if (value != field) { field = value; invalidate() } }
    var blinks = false
        set(value) {
            if (value == field) return
            field = value
            blink()
        }
    private var isDark = false
    private val turn = Runnable { isDark = !isDark; invalidate(); blink(false) }

    private fun blink(anew: Boolean = true) {
        removeCallbacks(turn)
        if (anew && isDark) { isDark = false; invalidate() }
        if (blinks && hasFocus() && isAttachedToWindow) postDelayed(turn, 560)
    }

    override fun onDetachedFromWindow() {
        super.onDetachedFromWindow()
        removeCallbacks(turn)
    }

    var typeface: Typeface = Typeface.MONOSPACE
        set(value) { if (value != field) { field = value; face() } }

    /** How far lines are apart, by the size of the text. */
    var spread = 1.32f
        set(value) { if (value != field) { field = value; measure() } }

    var weight = 400f
        set(value) { if (value != field) { field = value; face() } }

    /** Between letters, in dp. */
    var spacing = 0f
        set(value) { if (value != field) { field = value; measure() } }
    var thick = 2f
        set(value) { if (value != field) { field = value; invalidate() } }
    var ligatures = true
        set(value) { if (value != field) { field = value; paint.fontFeatureSettings = if (value) null else "'liga' 0, 'calt' 0"; invalidate() } }

    private fun face() {
        paint.typeface = if (weight == 400f) typeface else Typeface.create(typeface, weight.toInt(), false)
        measure()
    }

    private fun measure() {
        @Suppress("DEPRECATION")
        paint.textSize = size * resources.displayMetrics.scaledDensity
        paint.letterSpacing = 0f
        cell = paint.measureText("m") + spacing * density
        // Of the size of the text, as Android wants it.
        paint.letterSpacing = spacing * density / paint.textSize
        line = spread * paint.textSize
        if (width > 0) fit()
        invalidate()
    }
    private var cell = 0f
    private var line = 0f

    /** Of the text, by which everything else goes. */
    var size = 0f
        set(value) {
            if (value == field) return
            field = value
            measure()
        }
    var onPinched: (Float) -> Unit = {}
    /** What is at a place: true if a tap there did something else than to ask for the keyboard. */
    var onTapped: (Int, Int) -> Boolean = { _, _ -> false }
    var onPick: (Int, Int) -> Unit = { _, _ -> }
    /** An end of what is picked is pulled there; whether it is the first one, before and after. */
    var onStretch: (Int, Int, Boolean) -> Boolean = { _, _, first -> first }
    var onPulled: (Boolean) -> Unit = {}

    /** The end that a finger has, if any: whether it is the first. */
    private var held: Boolean? = null
        set(value) {
            if ((value == null) != (field == null)) onPulled(value != null)
            field = value
        }

    /** Where the finger is, for as long as it is beyond the edge and what is out of sight comes along. */
    private var pulled = 0f to 0f
    private val goOn = object : Runnable {
        override fun run() {
            if (held == null) return
            pull(pulled.first, pulled.second)
            if (pulled.second < 0 || pulled.second >= height) postDelayed(this, 70)
        }
    }

    private fun pull(x: Float, y: Float) {
        pulled = x to y
        held = onStretch(kotlin.math.floor(y / line).toInt(), ((x - edge) / cell).toInt().coerceAtLeast(0), held ?: false)
    }

    /** The end of what is picked that is near enough to be meant. */
    private fun endAt(x: Float, y: Float): Boolean? {
        val (first, last) = screen?.picked?.takeIf { it.size == 2 } ?: return null
        fun far(end: List<Int>, isLast: Boolean) =
            kotlin.math.hypot(x - (edge + (end[1] + if (isLast) 1 else 0) * cell), y - ((end[0] + 1) * line + knob))
        val (one, other) = far(first, false) to far(last, true)
        return if (minOf(one, other) > 30 * density) null else one < other
    }

    private val knob get() = 7 * density
    private var isByKnob = false

    private val pinches = ScaleGestureDetector(context, object : ScaleGestureDetector.SimpleOnScaleGestureListener() {
        override fun onScaleBegin(detector: ScaleGestureDetector): Boolean {
            parent.requestDisallowInterceptTouchEvent(true)
            return true
        }

        override fun onScale(detector: ScaleGestureDetector): Boolean {
            // In steps, as every one lays out the whole terminal anew.
            val next = (size * detector.scaleFactor * 2).roundToInt() / 2f
            if (next == size) return false
            size = next.coerceIn(7f, 24f)
            onPinched(size)
            return true
        }
    })

    private fun fit() = onSize(((width - 2 * edge) / cell).toInt().coerceAtLeast(8), (height / line).toInt().coerceAtLeast(2))

    private val edge = 12 * density
    private var scrolled = 0f

    private val gestures = GestureDetector(context, object : GestureDetector.SimpleOnGestureListener() {
        override fun onDown(e: MotionEvent) = true

        override fun onSingleTapUp(e: MotionEvent): Boolean {
            if (!onTapped((e.y / line).toInt(), ((e.x - edge) / cell).toInt().coerceAtLeast(0))) type()
            return true
        }

        override fun onLongPress(e: MotionEvent) {
            if (pinches.isInProgress) return
            onPick((e.y / line).toInt(), ((e.x - edge) / cell).toInt().coerceAtLeast(0))
            performHapticFeedback(android.view.HapticFeedbackConstants.LONG_PRESS)
            // The same finger goes on to pick more.
            held = false
            parent.requestDisallowInterceptTouchEvent(true)
        }

        override fun onScroll(e1: MotionEvent?, e2: MotionEvent, dx: Float, dy: Float): Boolean {
            if (e2.pointerCount > 1) return false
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
        size = 12.5f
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
    override fun onTouchEvent(event: MotionEvent): Boolean {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> endAt(event.x, event.y)?.let {
                isByKnob = true
                held = it
                parent.requestDisallowInterceptTouchEvent(true)
                return true
            }
            MotionEvent.ACTION_MOVE -> if (held != null) {
                // By a handle, the text above the finger is meant, not what the finger covers.
                pull(event.x, event.y - if (isByKnob) line else 0f)
                removeCallbacks(goOn)
                if (event.y < 0 || event.y >= height) postDelayed(goOn, 70)
                return true
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                isByKnob = false
                removeCallbacks(goOn)
                if (held != null) {
                    held = null
                    // Or the finger that picked something would tap it away.
                    val gone = MotionEvent.obtain(event).apply { action = MotionEvent.ACTION_CANCEL }
                    gestures.onTouchEvent(gone)
                    gone.recycle()
                    return true
                }
            }
        }
        pinches.onTouchEvent(event)
        return pinches.isInProgress || gestures.onTouchEvent(event) || super.onTouchEvent(event)
    }

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) = fit()

    private fun color(number: Int) = when {
        number == -1 -> ink
        number == -2 -> paper
        number == -3 -> look?.selection?.takeIf { it != 0 }?.or(0xff shl 24) ?: ((accent and 0xffffff) or (0x59 shl 24))
        // Found, and the one of them that is looked at.
        number == -4 -> 0x50e0a368
        number == -5 -> 0xc8e0a368.toInt()
        number < 16 -> look?.ansi?.getOrNull(number)?.or(0xff shl 24) ?: (if (dark) DARK else LIGHT)[number].toInt()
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
        screen.cursor?.takeIf { !isDark || !hasFocus() }?.let { (at, column, wanted) ->
            val shape = when (cursor) { "block" -> 0; "beam" -> 1; "line" -> 2; else -> wanted }
            paint.color = accent
            if (!hasFocus()) paint.alpha = 110
            val top = at * line
            when (shape) {
                1 -> canvas.drawRect(x(column), top, x(column) + thick * density, top + line, paint)
                2 -> canvas.drawRect(x(column), top + line - thick * density, x(column + 1), top + line, paint)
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
        screen.picked?.takeIf { it.size == 2 }?.let { (first, last) ->
            paint.color = accent
            listOf(first to 0, last to 1).forEach { (end, more) ->
                val (cx, cy) = x(end[1] + more) to (end[0] + 1) * line
                if (end[0] < 0 || end[0] >= height / line) return@forEach
                canvas.drawRect(cx - density, cy - line, cx + density, cy, paint)
                canvas.drawCircle(cx, cy + knob - density, knob, paint)
            }
        }
    }

    override fun onFocusChanged(gainFocus: Boolean, direction: Int, previouslyFocusedRect: android.graphics.Rect?) {
        super.onFocusChanged(gainFocus, direction, previouslyFocusedRect)
        blink()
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
        blink()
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
            KeyEvent.KEYCODE_INSERT -> "insert"
            in KeyEvent.KEYCODE_F1..KeyEvent.KEYCODE_F12 -> "f${event.keyCode - KeyEvent.KEYCODE_F1 + 1}"
            else -> null
        }
        // The left Alt is for the program; the right one makes letters on many keyboards.
        val alt = event.metaState and KeyEvent.META_ALT_RIGHT_ON == 0
        val letter = event.getUnicodeChar(event.metaState and KeyEvent.META_CTRL_MASK.inv() and if (alt) KeyEvent.META_ALT_MASK.inv() else -1)
        if (name == null && letter == 0) return false
        val text = letter.takeIf { it != 0 }?.let { String(Character.toChars(it)) }
        onPress(name ?: text!!.lowercase(), text.takeIf { name == null }, event)
        return true
    }
}

/** The fonts that a terminal can have here: those of the phone, and files that were brought. */
fun terminalFonts(context: Context): List<Pair<String, String>> =
    listOf("" to "The usual one", "serif-monospace" to "Serif", "cutive-mono" to "Cutive").distinctBy { Typeface.create(it.first.ifEmpty { "monospace" }, Typeface.NORMAL) } +
        fontFolder(context).listFiles().orEmpty().sortedBy { it.name }.map { it.name to it.nameWithoutExtension }

fun fontFolder(context: Context) = java.io.File(context.filesDir, "fonts").apply { mkdirs() }

fun terminalFont(context: Context, name: String): Typeface = runCatching {
    val file = java.io.File(fontFolder(context), name)
    when {
        name.isEmpty() -> Typeface.MONOSPACE
        file.isFile -> Typeface.createFromFile(file)
        else -> Typeface.create(name, Typeface.NORMAL)
    }
}.getOrDefault(Typeface.MONOSPACE)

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
    val held = remember { HeldKeys() }
    var view by remember { mutableStateOf<TerminalView?>(null) }
    var finding by remember(shell?.id) { mutableStateOf(false) }
    var pulls by remember { mutableStateOf(false) }
    val host = LocalView.current
    DisposableEffect(Unit) {
        onDispose {
            store.terminal("leave")
            // The keyboard would stay, for nobody.
            host.context.getSystemService(InputMethodManager::class.java).hideSoftInputFromWindow(host.windowToken, 0)
        }
    }
    fun key(name: String, text: String? = null, control: Boolean = false, shift: Boolean = false, alt: Boolean = false) {
        store.terminal(
            "key", "key" to JsonPrimitive(name), "text" to text?.let { JsonPrimitive(it) },
            "control" to JsonPrimitive(control || held.control > 0), "shift" to JsonPrimitive(shift || held.shift > 0),
            "alt" to JsonPrimitive(alt || held.alt > 0),
        )
        held.used()
    }

    Row(Modifier.fillMaxWidth().padding(end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        TabStrip(
            store.ownShells, shell, { it.id }, { it.label },
            "End this terminal", { store.chosenShell[it.folder] = it.id },
            { one -> store.closeShell(one.id) },
            { store.command("terminal_new") }, Modifier.weight(1f),
        )
        if (shell != null) RoundButton("search", "Find in the terminal", size = 38.dp, glyph = 16.dp) { finding = !finding }
    }
    val look = if (colors.dark) store.lookDark else store.lookLight
    val back = look?.let { Color(it.background or (0xff shl 24)) } ?: colors.canvas
    Column(Modifier.weight(1f).background(back).navigationBarsPadding().imePadding()) {

    val theme = colors
    val screen = store.screen?.takeIf { it.terminal == shell?.id }
    val id = shell?.id
    if (finding) SeekBar(store) { finding = false }
    val behind = (look?.background ?: theme.canvas.toArgb()) and 0xffffff
    LaunchedEffect(behind, store.prefs.terminalContrast) { store.terminal("clear", "paper" to JsonPrimitive(behind), "least" to JsonPrimitive(store.prefs.terminalContrast)) }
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
    val context = LocalContext.current
    val face = remember(store.prefs.terminalFont) { terminalFont(context, store.prefs.terminalFont) }
    fun TerminalView.show(screen: Screen?) {
        this.screen = screen
        dark = theme.dark
        this.look = look
        ink = look?.foreground?.or(0xff shl 24) ?: theme.text.toArgb()
        paper = look?.background?.or(0xff shl 24) ?: theme.canvas.toArgb()
        accent = look?.cursor?.or(0xff shl 24) ?: theme.accent.toArgb()
        size = store.prefs.terminalText
        typeface = face
        weight = store.prefs.terminalWeight
        spacing = store.prefs.terminalSpacing
        thick = store.prefs.terminalThick
        ligatures = store.prefs.terminalLigatures
        spread = store.prefs.terminalLine
        cursor = store.prefs.terminalCursor
        blinks = store.prefs.terminalBlinks
        invalidate()
    }
    // One view for all of them, so that the keyboard stays. The one before is a picture that fades.
    val latest = remember { mutableStateOf<Screen?>(null) }
    val before = remember(id) { latest.value }
    val at = remember(id) { bounded(if (before == null) 1f else 0f) }
    LaunchedEffect(id, screen != null) { if (screen != null) at.animateTo(1f, glide()) }
    SideEffect { if (screen != null) latest.value = screen }
    LaunchedEffect(view, id != null) { if (id != null && store.prefs.keyboardOpens) view?.type() }
    Box(Modifier.weight(1f).fillMaxWidth().padding(top = 4.dp)) {
        if (at.value < 1f && before != null) {
            AndroidView({ TerminalView(it) }, Modifier.fillMaxSize().graphicsLayer { alpha = 1f - at.value; translationX = -14.dp.toPx() * at.value }) { it.show(before) }
        }
        val moved = Modifier.graphicsLayer { alpha = at.value; translationX = 14.dp.toPx() * (1f - at.value) }
        AndroidView({ TerminalView(it).also { made -> view = made; made.heard = { store.terminalText().trimEnd().takeLast(4000) } } }, Modifier.fillMaxSize().then(moved)) { it ->
            it.show(screen)
            it.onSize = { columns, lines -> room = columns to lines }
            it.onPinched = { size -> store.prefs.terminalText = size }
            it.onTapped = tapped@{ line, column ->
                // A tap beside what is picked lets go of it, and does no more.
                if (store.screen?.picked != null) {
                    store.terminal("let_go")
                    return@tapped true
                }
                val lead = store.leadAt(line, column) ?: return@tapped false
                val (to, file) = lead.to to lead.file
                when {
                    // Of the computer, not of this phone.
                    to != null && Regex("""(https?://)?(localhost|127\.0\.0\.1|\[::1])(:.*|/.*|$)""").matches(to) -> {
                        store.wantsPage = if ("://" in to) to else "http://$to"
                        nav.show(Tool.Browser)
                    }
                    to != null -> store.follow(it.context, to, lead.shown)
                    file != null && !store.look(file) -> {
                        store.readFile(file.removePrefix(store.meta.cwd.orEmpty()).removePrefix("/").removePrefix("./"), lead.line)
                        nav.show(Tool.Files)
                    }
                }
                true
            }
            it.onPick = { line, column -> store.pick(line, column) }
            it.onStretch = { line, column, first -> store.stretch(line, column, first) }
            it.onPulled = { pulls = it }
            // One letter can go with Ctrl; more are what a keyboard made of a word.
            it.onText = { text -> if (text.length == 1) key(text.lowercase(), text) else store.terminal("key", "key" to JsonPrimitive(""), "text" to JsonPrimitive(text)) }
            it.onKey = { name -> key(name) }
            it.onPress = { name, text, event -> key(name, text, event.isCtrlPressed, event.isShiftPressed, event.isAltPressed && event.metaState and KeyEvent.META_ALT_RIGHT_ON == 0) }
            it.onScroll = { lines -> store.terminal("scroll", "lines" to JsonPrimitive(lines)) }
        }
        if (id == null) Box(Modifier.fillMaxSize(), Alignment.Center) { Working() }
        // What was picked, once the finger is off it.
        if (screen?.picked != null && !pulls) Picked(store, nav, Modifier.align(Alignment.TopCenter))
        if ((screen?.back ?: 0) > 0) RoundButton(
            "arrow-down", "To the end", Modifier.align(Alignment.BottomEnd).padding(6.dp).appears(), lit = Lit.Menu,
        ) { store.terminal("go", "to" to JsonPrimitive("end")) }
    }
    KeyRow(store, nav, held, ::key) {
        val hands = host.context.getSystemService(InputMethodManager::class.java)
        if (view?.hasFocus() == true && androidx.core.view.ViewCompat.getRootWindowInsets(host)?.isVisible(androidx.core.view.WindowInsetsCompat.Type.ime()) == true) hands.hideSoftInputFromWindow(host.windowToken, 0)
        else view?.type()
    }
}
}

/** What one can do with the text that is picked. */
@Composable
private fun Picked(store: Store, nav: Navigator, modifier: Modifier) = Row(
    modifier.padding(8.dp).appears().lit(Lit.Menu, RoundedCornerShape(16.dp)).padding(5.dp), Arrangement.spacedBy(2.dp), Alignment.CenterVertically,
) {
    @Composable
    fun act(name: String, onTap: () -> Unit) = Box(Modifier.tap(onTap = onTap).heightIn(min = 40.dp).padding(horizontal = 13.dp), Alignment.Center) {
        Txt(name, size = 14.5.sp, weight = FontWeight.Medium, lines = 1)
    }
    act("Copy") {
        store.picked?.let {
            store.copy(it)
            store.toast = "Copied"
        }
        store.terminal("let_go")
    }
    act("Add to message") {
        store.picked?.let { quote("From the terminal:", "", it) }
        store.terminal("let_go")
        nav.place = null
    }
    act("All") { store.terminal("pick_all") }
}

/** Looks for words in all that a terminal still has, latest first. */
@Composable
private fun SeekBar(store: Store, close: () -> Unit) {
    var query by remember { mutableStateOf("") }
    var found by remember { mutableStateOf("") }
    val focus = remember { androidx.compose.ui.focus.FocusRequester() }
    LaunchedEffect(Unit) { focus.requestFocus() }
    LaunchedEffect(query) {
        kotlinx.coroutines.delay(150)
        found = store.seek(query)
    }
    DisposableEffect(Unit) { onDispose { store.seek("") } }
    androidx.activity.compose.BackHandler(onBack = close)
    Row(Modifier.padding(horizontal = 10.dp, vertical = 4.dp).fillMaxWidth().lit(Lit.Menu, RoundedCornerShape(18.dp)).padding(6.dp), verticalAlignment = Alignment.CenterVertically) {
        Search(query, Modifier.weight(1f), "Find in the terminal", focus) { query = it }
        if (found.isNotEmpty()) Txt(found, Modifier.padding(start = 10.dp), size = 13.sp, color = colors.muted)
        RoundButton("up", "Earlier", size = 38.dp, glyph = 17.dp) { found = store.seekOn(true) }
        RoundButton("down", "Later", size = 38.dp, glyph = 17.dp) { found = store.seekOn(false) }
        RoundButton("close", "Close", size = 38.dp, glyph = 16.dp, onTap = close)
    }
}
