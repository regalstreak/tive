package app.tive

import androidx.compose.ui.geometry.Size
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.draw.drawBehind
import android.content.Intent
import androidx.activity.BackEventCompat
import androidx.activity.compose.BackHandler
import androidx.activity.compose.PredictiveBackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.lerp
import androidx.compose.ui.unit.min
import androidx.compose.ui.unit.sp
import kotlin.coroutines.cancellation.CancellationException
import kotlin.math.abs
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlin.math.roundToInt

/** Full pages that slide over the chat. */
sealed interface Place {
    data class Tools(val tool: Tool) : Place
    data object Settings : Place
    data object Schedules : Place
    data object Agents : Place
    data object Pair : Place
}

/** What rises from the bottom. */
sealed interface Sheet {
    data object Models : Sheet
    /** The ways to say something while the agent works: `now`, `later` or `beside`. */
    data class Sending(val pick: (String) -> Unit) : Sheet
    data class Prompts(val fresh: String? = null) : Sheet
    /** The keys above the keyboard, and what text in a terminal looks like. */
    data object Keys : Sheet
    /** An agent to add to the computer. */
    data object NewAgent : Sheet
    /** Something of another app, for a chat to be chosen. */
    data class Share(val intent: Intent) : Sheet
    /** Those one can go to. */
    data object Computers : Sheet
    /** Of the agent of this chat. */
    data object Accounts : Sheet
    data object TerminalText : Sheet
    /** Everything that is open in the project. */
    data object Open : Sheet
    data class Arrange(val block: OpenBlock) : Sheet
    data class Tab(val at: Int) : Sheet
    data object Issues : Sheet
    /** Agents to give the same task to. */
    data object Compare : Sheet
    /** An MCP server, by name: which agents have it. Null for a new one. */
    data class Server(val name: String?) : Sheet
    data object Skills : Sheet
    /** Colors of terminals, for the dark or for the light. */
    data class Looks(val dark: Boolean) : Sheet
    data object Add : Sheet
    data object Folders : Sheet
    data object Usage : Sheet
    data object Dictation : Sheet
    data class Chat(val session: Session) : Sheet
    data class Said(val message: Message) : Sheet
    data class Project(val folder: String) : Sheet
    data class Queued(val message: app.tive.Queued) : Sheet
    /** A page that an agent has open. */
    data class Live(val page: String) : Sheet
    /** What an item in a view of a plugin offers. */
    data class Menu(val title: String, val items: List<Part>, val pick: (Part) -> Unit) : Sheet
}

class Navigator {
    var place by mutableStateOf<Place?>(null)
    var sheet by mutableStateOf<Sheet?>(null)

    /** The tool last looked at, which a swipe brings back. */
    var tool by mutableStateOf(Tool.Changes)

    /** Searching in the open chat. */
    var finding by mutableStateOf(false)

    fun show(tool: Tool) {
        this.tool = tool
        place = Place.Tools(tool)
    }

    /** The earlier message being written again. */
    var editing by mutableStateOf<Message?>(null)
}

/** The chat lies on top. It slides to the right off the sidebar, and to the left off the tools. */
@Composable
fun Shell(store: Store, shared: Intent?, onShared: () -> Unit, askToNotify: () -> Unit) {
    val nav = remember { Navigator() }
    if (store.computers.isEmpty()) {
        Box(Modifier.fillMaxSize().background(colors.canvas)) {
            PairPage(store, null) {}
            Toast(store)
        }
        return
    }
    val scope = rememberCoroutineScope()
    val focus = LocalFocusManager.current
    BoxWithConstraints(Modifier.fillMaxSize().background(colors.frame)) {
        val sidebar = min(maxWidth * 0.84f, 360.dp)
        val travel = with(LocalDensity.current) { sidebar.toPx() }
        // 0 is the chat, 1 the sidebar.
        val open = remember { bounded(0f) }
        fun show(sidebar: Boolean, speed: Float = 0f) = scope.launch {
            if (sidebar) focus.clearFocus()
            open.animateTo(if (sidebar) 1f else 0f, glide(), speed / travel)
        }
        // A view that was just opened, by the user or by the agent of this chat.
        LaunchedEffect(store.viewsCalled) { if (store.viewsCalled > 0) nav.show(Tool.Plugins) }
        LaunchedEffect(store.shellsCalled) { if (store.shellsCalled > 0) nav.show(Tool.Terminal) }
        LaunchedEffect(store.filesCalled) { if (store.filesCalled > 0) nav.show(Tool.Files) }
        LaunchedEffect(store.pagesCalled) { if (store.pagesCalled > 0) nav.show(Tool.Browser) }
        LaunchedEffect(store.composeCalled) { if (store.composeCalled > 0) nav.place = null }
        LaunchedEffect(store.wantsAgents) {
            if (!store.wantsAgents) return@LaunchedEffect
            store.wantsAgents = false
            nav.sheet = null
            nav.place = Place.Agents
        }
        LaunchedEffect(store.called) {
            if (store.called == 0) return@LaunchedEffect
            nav.place = null
            nav.sheet = null
            show(false)
        }
        LaunchedEffect(shared, store.sessions.isEmpty()) {
            val intent = shared ?: return@LaunchedEffect
            // From a chat that the system offered, it is clear where it goes.
            val chosen = intent.getStringExtra(Intent.EXTRA_SHORTCUT_ID)
            if (store.sessions.isEmpty()) return@LaunchedEffect
            nav.place = null
            show(false)
            if (chosen != null && store.sessions.any { it.sid == chosen }) store.share(intent, chosen) else nav.sheet = Sheet.Share(intent)
            onShared()
        }
        val side = remember { Side(nav.place) }
        val wide = constraints.maxWidth.toFloat()
        // On a tablet or an unfolded phone there is room for the chat and something beside it.
        val isPair = maxWidth >= 640.dp && maxHeight >= 480.dp
        val chatWide = if (isPair) maxWidth * store.prefs.chatShare else 0.dp
        // From 1, the sidebar, by way of 0, the chat, to -1, the tools: where a finger has it.
        var spot by remember { mutableFloatStateOf(0f) }
        var least by remember { mutableFloatStateOf(0f) }
        fun hold(at: Float) {
            spot = at.coerceIn(least, 1f)
            if (spot < 0f && side.shown == null) {
                side.shown = Place.Tools(nav.tool)
                focus.clearFocus()
            }
            val (sidebar, tools) = spot.coerceAtLeast(0f) to 1f + spot.coerceAtMost(0f)
            scope.launch { open.snapTo(sidebar) }
            if (side.shown != null) scope.launch { side.at.snapTo(tools) }
        }
        fun letGo(opens: Boolean, speed: Float = 0f) {
            if (spot >= 0f) {
                // Pulled out and pushed back in one go.
                side.shown = null
                show(opens, speed)
            } else if (opens) {
                side.speed = speed / wide
                nav.show(nav.tool)
            } else {
                scope.launch { side.leave(speed / wide) }
            }
        }
        // Set with the first move, as word of a start can come after it.
        var moving by remember { mutableStateOf(false) }
        // The system can take a finger away, and nobody says that it was let go.
        LaunchedEffect(nav.place) { moving = false }
        val drag = rememberDraggableState { by ->
            if (!moving) {
                moving = true
                spot = open.value
                // From the sidebar, it goes no further than the chat.
                least = if (spot > 0f) 0f else -1f
            }
            val before = opensFrom(spot)
            hold(spot + by / if (spot > 0f || (spot == 0f && by > 0f)) travel else wide)
            // Let go of here, it does something else than a moment ago.
            if (opensFrom(spot) != before) store.feel(Feel.Edge)
        }
        // The chats are what lies behind a chat; behind them is the way out. A swipe
        // from the edge of the screen belongs to the system, which tells of it here:
        // from the right, it is for the tools.
        var held by remember { mutableStateOf(false) }
        PredictiveBackHandler(held || open.targetValue == 0f) { swipe ->
            held = true
            moving = false
            least = -1f
            spot = 0f
            var right = false
            try {
                swipe.collect { event ->
                    right = event.swipeEdge == BackEventCompat.EDGE_RIGHT
                    if (event.touchX.isFinite() && event.progress > 0f) hold(if (right) event.touchX / wide - 1f else event.touchX / travel)
                }
                if (right) nav.show(nav.tool) else show(true)
            } catch (gone: CancellationException) {
                letGo(false)
                throw gone
            } finally {
                held = false
                moving = false
            }
        }
        // With the chats open, back closes them; the same handler above is off then.
        BackHandler(open.targetValue > 0f) { show(false) }
        val back = { nav.place = if (nav.place == Place.Pair) Place.Settings else null }
        val page: @Composable (Place) -> Unit = { place ->
            when (place) {
                is Place.Tools -> ToolsPage(store, nav, place.tool) { nav.place = null }
                Place.Settings -> SettingsPage(store, nav, askToNotify) { nav.place = null }
                Place.Schedules -> SchedulesPage(store, { nav.place = null }) { nav.place = null; show(false) }
                Place.Agents -> RosterPage(store, nav, back) { nav.place = null; show(false) }
                Place.Pair -> PairPage(store, back) { nav.place = null }
            }
        }
        // Where a sheet is; what it lies on steps back for it.
        val sheet = remember { Pull() }
        Box(Modifier.fillMaxSize().background(colors.canvas))
        Box(Modifier.fillMaxSize().behindSheet(sheet).background(colors.frame)) {
        Box(
            Modifier.fillMaxSize().draggable(
                drag, Orientation.Horizontal, enabled = nav.place == null,
                onDragStopped = { speed ->
                    if (!moving) return@draggable
                    moving = false
                    val toTools = spot < 0f
                    val opens = if (abs(speed) > 600f) speed > 0 != toTools else opensFrom(spot)
                    letGo(opens, speed)
                },
            ),
        ) {
            Box(
                Modifier.width(sidebar).graphicsLayer {
                    translationX = -travel * 0.22f * (1f - open.value)
                    alpha = open.value
                },
            ) { Sidebar(store, nav) { show(false) } }
            // Another computer is connected from the settings.
            Aside(side, side.shown is Place.Tools, back, chatWide, { nav.step(store, 1) }, page)
            val away = if (side.shown is Place.Tools) 1f - side.at.value else 0f
            val canvas = colors.canvas
            Box(
                Modifier
                    .offset { IntOffset((travel * open.value - if (isPair) 0f else (wide + 1f) * away).roundToInt(), 0) }
                    .then(if (isPair) Modifier.width(lerp(this@BoxWithConstraints.maxWidth, chatWide, away)).fillMaxHeight() else Modifier.fillMaxSize())
                    .drawBehind {
                        // It has no edge: what it slides over goes dark towards it. At rest there is nothing of that.
                        val share = if (away > 0f) away else open.value
                        val reach = 28.dp.toPx() * if (away > 0f) 1f else -1f
                        val edge = if (away > 0f) size.width else 0f
                        val ends = listOf(canvas, canvas.copy(alpha = 0f))
                        drawRect(
                            if (reach > 0f) Brush.horizontalGradient(ends, edge, edge + reach) else Brush.horizontalGradient(ends.reversed(), edge + reach, edge),
                            Offset(edge.coerceAtMost(edge + reach), 0f), Size(abs(reach), size.height), alpha = 4f * share * (1f - share),
                        )
                    }
                    .background(canvas),
            ) {
                val openFile = { path: String ->
                    if (!store.look(path) && !store.openByPlugin(path)) {
                        store.readFile(path)
                        nav.show(Tool.Files)
                    }
                }
                CompositionLocalProvider(LocalOpenFile provides openFile) {
                    ChatPage(store, nav) { show(true) }
                }
                // Beside the open sidebar, the chat only brings itself back.
                if (open.value > 0f) {
                    Box(
                        Modifier.fillMaxSize().background(Color.Black.copy(alpha = 0.35f * open.value))
                            .tap(shrink = 1f, label = "Back to the chat") { show(false) },
                    )
                }
            }
            if (isPair && side.shown is Place.Tools) Between(chatWide + sidebar * open.value, side.at.value) { by -> store.prefs.chatShare += by / wide }
        }
        SideMoves(side, nav.place, back)
        Aside(side, side.shown != null && side.shown !is Place.Tools, back, content = page)
        }
        val pickers = rememberPickers(store)
        SheetHost(nav.sheet, { nav.sheet = null }, sheet) { Sheets(store, nav, pickers, it) }
        Viewer(store, nav)
        Toast(store)
        Offered(store)
    }
}

/** Far enough towards the sidebar, or the tools, to go there when let go. */
private fun opensFrom(spot: Float) = abs(spot) > if (spot < 0f) 0.35f else 0.5f

/** Where the page at the right is: at 0 in place, at 1 out of sight. */
private class Side(place: Place?) {
    var shown by mutableStateOf(place)
    val at = bounded(if (place == null) 1f else 0f)

    /** Of the finger that let go of it. */
    var speed = 0f
    private var stays = place != null

    /** Someone lets go of it. What is on its way out already goes on, as closing it once more would change nothing. */
    suspend fun letGo(speed: Float, fast: Float, onClose: () -> Unit) {
        val goes = speed > fast || (speed > -fast && at.value > 0.4f)
        if (!stays) leave(speed)
        else if (goes) { this.speed = speed; onClose() }
        else at.animateTo(0f, glide(), speed)
    }

    suspend fun come(place: Place) {
        stays = true
        shown = place
        at.animateTo(0f, glide(), speed.also { speed = 0f })
    }

    suspend fun leave(speed: Float = 0f) {
        stays = false
        at.animateTo(1f, glide(), speed)
        shown = null
    }
}

@Composable
private fun SideMoves(side: Side, place: Place?, onClose: () -> Unit) {
    LaunchedEffect(place) { if (place != null) side.come(place) else side.leave(side.speed.also { side.speed = 0f }) }
    BackHandler(place != null, onClose)
}

/**
 * A page at the right, which can be dragged away again. The tools lie beneath the chat, as the sidebar does, and
 * barely move while the chat slides off them. What is opened from the sidebar comes over everything.
 */
@Composable
private fun Aside(
    side: Side, isHere: Boolean, onClose: () -> Unit, start: Dp = 0.dp, onNext: () -> Unit = {}, content: @Composable (Place) -> Unit,
) {
    val scope = rememberCoroutineScope()
    val at = side.at
    val page = side.shown?.takeIf { isHere } ?: return
    val beneath = page is Place.Tools
    BoxWithConstraints(Modifier.padding(start = start).fillMaxSize()) {
        val width = constraints.maxWidth.toFloat()
        // Pulled on from where it is in place, it makes way for the next thing that is open.
        var over by remember { mutableFloatStateOf(0f) }
        val drag = rememberDraggableState { by ->
            over = if (at.value > 0f || !beneath) 0f else (over + by).coerceAtMost(0f)
            if (over == 0f) scope.launch { at.snapTo((at.value + by / width).coerceIn(0f, 1f)) }
        }
        if (!beneath) Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = 0.4f * (1f - at.value))))
        Box(
            Modifier
                .graphicsLayer {
                    translationX = width * at.value * if (beneath) 0.22f else 1f
                    if (beneath) alpha = 1f - 0.7f * at.value
                }
                .fillMaxSize()
                .background(colors.canvas)
                .solid()
                .draggable(
                    drag, Orientation.Horizontal,
                    // Not in the scope of the drag, which ends with the next touch.
                    onDragStopped = { speed ->
                        val goesOn = over < -width * 0.22f || (over < 0f && speed < -600f)
                        over = 0f
                        if (goesOn) onNext() else scope.launch { side.letGo(speed / width, 600f / width, onClose) }
                    },
                ),
        ) { content(page) }
    }
}

/** The line between the chat and what is beside it, to be dragged. */
@Composable
private fun Between(at: Dp, away: Float, onDrag: (Float) -> Unit) = Box(
    Modifier.offset(x = at - 14.dp).width(28.dp).fillMaxHeight().graphicsLayer { alpha = 1f - away }
        .draggable(rememberDraggableState(onDrag), Orientation.Horizontal),
    Alignment.Center,
) {
    Box(Modifier.width(1.dp).fillMaxHeight().background(colors.hairline))
    Box(Modifier.width(4.dp).height(36.dp).background(colors.faint, RoundedCornerShape(2.dp)))
}

@Composable
private fun Toast(store: Store) {
    val text = store.toast
    var shown by remember { mutableStateOf("") }
    val at = remember { bounded(0f) }
    LaunchedEffect(text) {
        if (text != null) {
            shown = text
            at.animateTo(1f, glide())
            delay(3000L + text.length * 25L + if (store.undo?.text == text) 4000L else 0L)
            store.toast = null
        } else {
            at.animateTo(0f, glide())
        }
    }
    if (at.value == 0f) return
    Raised(at.value, { store.toast = null }) {
        // A live region, so that a toast is read out as it appears.
        val undo = store.undo?.takeIf { it.text == shown }
        Row(verticalAlignment = Alignment.CenterVertically) {
            Txt(
                shown, Modifier.weight(1f, fill = false).padding(horizontal = 16.dp, vertical = 11.dp).semantics { liveRegion = LiveRegionMode.Polite },
                size = 14.sp, lines = 8,
            )
            if (undo != null) {
                Pill("Undo", height = 38.dp, modifier = Modifier.padding(end = 8.dp, top = 6.dp, bottom = 6.dp)) {
                    store.undo = null
                    store.toast = null
                    undo.act()
                }
            }
        }
    }
}

/** A program may not touch the clipboard by itself, but someone may want what it has. */
@Composable
private fun Offered(store: Store) {
    val offer = store.offered
    var shown by remember { mutableStateOf(offer) }
    val at = remember { bounded(0f) }
    val ready = settled(offer)
    LaunchedEffect(offer) {
        if (offer != null) {
            shown = offer
            at.animateTo(1f, glide())
            delay(12_000)
            store.offered = null
        } else {
            at.animateTo(0f, glide())
        }
    }
    val text = shown?.text ?: return
    if (at.value == 0f) return
    val lines = text.trimEnd().count { it == '\n' } + 1
    Raised(at.value, { store.offered = null }) {
        Row(Modifier.padding(start = 16.dp, end = 8.dp, top = 8.dp, bottom = 8.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Txt(if (lines > 1) "A program wants to copy $lines lines" else "A program wants to copy", size = 14.sp)
                Txt(plain(text.replace("\n", " ⏎ "), 200), size = 13.sp, color = colors.muted, family = Mono, lines = 3)
            }
            Pill("Copy", primary = true, enabled = ready, height = 38.dp) {
                if (store.offered === offer && offer != null) {
                    store.copy(offer.text)
                    store.offered = null
                }
            }
        }
    }
}

/** What comes down from the top, over everything, and goes when tapped. */
@Composable
private fun Raised(at: Float, onTap: () -> Unit, content: @Composable () -> Unit) =
    Box(Modifier.fillMaxSize().statusBarsPadding().imePadding().padding(top = 60.dp), Alignment.TopCenter) {
        val shape = RoundedCornerShape(16.dp)
        Box(
            Modifier
                .graphicsLayer { alpha = at; translationY = -12.dp.toPx() * (1f - at) }
                .padding(horizontal = 20.dp)
                .widthIn(max = 480.dp)
                .shadow(16.dp, shape)
                .tap(onTap = onTap)
                .lit(Lit.Menu, shape),
        ) { content() }
    }

/** A page's top line. */
@Composable
fun PageHead(title: String, onBack: () -> Unit, end: @Composable () -> Unit = {}) = androidx.compose.foundation.layout.Row(
    Modifier.fillMaxWidth().statusBarsPadding().padding(start = 6.dp, end = 10.dp, top = 6.dp, bottom = 6.dp),
    verticalAlignment = Alignment.CenterVertically,
) {
    RoundButton("back", "Back", size = 44.dp, onTap = onBack)
    Txt(
        title, Modifier.padding(start = 4.dp).semantics { heading() }, size = 18.sp,
        weight = androidx.compose.ui.text.font.FontWeight.SemiBold, lines = 1,
    )
    Gap()
    end()
}

/** Nothing to show because the computer cannot be reached, with a way to try again. */
@Composable
fun Offline(store: Store, modifier: Modifier = Modifier) = Column(
    modifier.fillMaxWidth().padding(32.dp), Arrangement.Center, Alignment.CenterHorizontally,
) {
    Txt("Cannot reach your computer", size = 17.sp, weight = androidx.compose.ui.text.font.FontWeight.Medium)
    Txt("Is it awake and online?", Modifier.padding(top = 4.dp, bottom = 20.dp), color = colors.muted, align = androidx.compose.ui.text.style.TextAlign.Center)
    Pill("Try again") { store.wake() }
}
