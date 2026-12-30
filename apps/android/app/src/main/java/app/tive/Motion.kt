package app.tive

import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.snapshots.Snapshot
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.lerp
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import kotlin.math.roundToInt
import kotlinx.coroutines.launch

/** One page gives way to another beside it: they fade across, and move a little. */
@Composable
fun <T> Swap(
    page: T, modifier: Modifier = Modifier, key: (T) -> Any? = { it }, at: (T) -> Int, content: @Composable (T) -> Unit,
) {
    val far = with(LocalDensity.current) { 14.dp.roundToPx() }
    AnimatedContent(
        page, modifier,
        transitionSpec = {
            val way = if (at(targetState) < at(initialState)) -far else far
            (fadeIn(glide()) + slideInHorizontally(glide()) { way })
                .togetherWith(fadeOut(glide()) + slideOutHorizontally(glide()) { -way }) using null
        },
        contentKey = key,
    ) { content(it) }
}

/** The background of the chosen one of a few, which slides to the next. */
class Slide {
    private val places = mutableStateMapOf<Any, Rect>()
    private var room: LayoutCoordinates? = null
    private var chosen: Any? = null
    private var from: Rect? = null
    private var at = Animatable(1f)

    private fun now(): Rect? {
        // What is new has no place yet.
        val to = places[chosen ?: return null] ?: return from
        return from?.let { lerp(it, to, at.value) } ?: to
    }

    @Composable
    fun Follow(next: Any?) {
        val moving = remember(next) {
            from = Snapshot.withoutReadObservation { now() }
            chosen = next
            Animatable(0f).also { at = it }
        }
        LaunchedEffect(moving) { moving.animateTo(1f, glide()) }
    }

    /** For what holds them all. */
    fun behind(look: Look, corner: Dp) = behind { drawLit(look, it, corner.toPx()) }

    fun behind(draw: DrawScope.(Rect) -> Unit) = Modifier.onPlaced { room = it }.clipToBounds().drawBehind { now()?.let { draw(it) } }

    /** For each of them. */
    fun place(key: Any) = Modifier.onGloballyPositioned { here ->
        room?.takeIf { it.isAttached }?.let { places[key] = it.localBoundingBoxOf(here, clipBounds = false) }
    }
}

/** Makes room little by little for what comes to stand in it, and cuts nothing off meanwhile. */
fun Modifier.grows() = composed {
    val scope = rememberCoroutineScope()
    val height = remember { Animatable(0f) }
    layout { measurable, constraints ->
        val box = measurable.measure(constraints)
        if (height.targetValue != box.height.toFloat()) scope.launch { height.animateTo(box.height.toFloat(), glide()) }
        val now = height.value.roundToInt()
        layout(box.width, now) { box.place(0, now - box.height) }
    }
}

/** Fades in and rises a little when it is first there. */
fun Modifier.appears() = composed {
    val at = remember { bounded(0f) }
    LaunchedEffect(at) { at.animateTo(1f, glide()) }
    graphicsLayer { alpha = at.value; translationY = 10.dp.toPx() * (1f - at.value) }
}

/** What takes the place of something else comes in from the side its tab is at. */
fun Modifier.turns(rank: Int) = composed {
    val phase = remember { Animatable(1f) }
    val last = remember { intArrayOf(rank, 0) }
    LaunchedEffect(rank) {
        if (rank != last[0]) {
            last[1] = if (rank > last[0]) 1 else -1
            last[0] = rank
            phase.snapTo(0f)
            phase.animateTo(1f, glide())
        }
    }
    graphicsLayer { alpha = phase.value; translationX = 18.dp.toPx() * last[1] * (1f - phase.value) }
}

/** A keyboard has no business staying up while a list is thrown. */
fun Modifier.dismissKeyboardOnScroll(list: LazyListState) = composed {
    val focus = LocalFocusManager.current
    LaunchedEffect(list) {
        snapshotFlow { list.isScrollInProgress }.collect { if (it) focus.clearFocus() }
    }
    this
}

/** What scrolls goes under what is above and below it, into `color`, and is not cut off there. Where the list ends, there is nothing of that. */
fun Modifier.goesUnder(list: LazyListState, color: Color) = drawWithContent {
    drawContent()
    val reach = 28.dp.toPx()
    val above = if (list.firstVisibleItemIndex > 0) 1f else (list.firstVisibleItemScrollOffset / reach).coerceAtMost(1f)
    val last = list.layoutInfo.visibleItemsInfo.lastOrNull()
    val left = if (last == null) 0f else if (last.index < list.layoutInfo.totalItemsCount - 1) reach else (last.offset + last.size - list.layoutInfo.viewportEndOffset).toFloat()
    val ends = listOf(color, color.copy(alpha = 0f))
    drawRect(Brush.verticalGradient(ends, 0f, reach), size = Size(size.width, reach), alpha = above)
    drawRect(Brush.verticalGradient(ends.reversed(), size.height - reach, size.height), Offset(0f, size.height - reach), Size(size.width, reach), alpha = (left / reach).coerceIn(0f, 1f))
}
