package app.tive

import androidx.compose.animation.core.animate
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import kotlinx.coroutines.flow.collectLatest
import androidx.compose.runtime.derivedStateOf
import androidx.compose.ui.graphics.SolidColor
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.unit.Velocity
import androidx.compose.ui.unit.dp

/**
 * Where something is that a finger can pull away: in place at 0, out of sight at 1. Only a finger on it keeps it
 * between the two. However that ends, also when the system takes the finger away, it goes where it belongs.
 */
class Pull {
    var at by mutableFloatStateOf(1f)
        private set
    private var isTouched = false
    private var isHeld by mutableStateOf(false)

    /** Of the finger that threw it out of sight, in heights a second. */
    var speed = 0f

    /** Goes along with a finger, and says how far. */
    fun by(share: Float): Float {
        // Word of a move can come after that of its end.
        if (!isTouched) return 0f
        isHeld = true
        val before = at
        at = (at + share).coerceIn(0f, 1f)
        return at - before
    }

    /** Stays with it until cancelled, as a finger can stop it at any time. */
    suspend fun goTo(end: Float, onThere: () -> Unit) = snapshotFlow { isHeld }.collectLatest { isHeld ->
        if (isHeld) return@collectLatest
        animate(at, end, speed.also { speed = 0f }, glide()) { now, _ -> at = now.coerceIn(0f, 1f) }
        onThere()
    }

    /** For what the finger is on. */
    val touched = Modifier.pointerInput(this) {
        awaitEachGesture {
            awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
            isTouched = true
            try {
                do {
                    val event = awaitPointerEvent(PointerEventPass.Initial)
                } while (event.changes.any { it.pressed })
            } finally {
                isTouched = false
                isHeld = false
            }
        }
    }
}

/** What a sheet lies on steps back while it is there, with nothing around it. */
@Composable
fun Modifier.behindSheet(pull: Pull): Modifier {
    val isBack by remember { derivedStateOf { pull.at < 1f } }
    return graphicsLayer {
        scaleX = 1f - 0.075f * (1f - pull.at)
        scaleY = scaleX
        shape = RoundedCornerShape(26.dp)
        clip = isBack
    }
}

/** What rises from the bottom, follows a finger, and goes where it is thrown. */
@Composable
fun <T : Any> SheetHost(sheet: T?, onClose: () -> Unit, pull: Pull = remember { Pull() }, content: @Composable (T) -> Unit) {
    val focus = LocalFocusManager.current
    var shown by remember { mutableStateOf(sheet) }
    var height by remember { mutableIntStateOf(1) }
    val isOpen by rememberUpdatedState(sheet != null)
    val close by rememberUpdatedState(onClose)
    LaunchedEffect(sheet) {
        if (sheet != null) {
            shown = sheet
            focus.clearFocus()
        }
        pull.goTo(if (sheet != null) 0f else 1f) { if (sheet == null) shown = null }
    }
    // Made anew each time, so that it comes before those of the pages beneath.
    if (sheet != null) BackHandler(onBack = onClose)
    val current = shown ?: return
    fun drop(speed: Float) {
        if (!isOpen || speed < -900f || (speed < 900f && pull.at < 0.35f)) return
        pull.speed = speed / height
        close()
    }
    // A list inside gives the sheet what it has no use for.
    val nested = remember {
        object : NestedScrollConnection {
            override fun onPreScroll(available: Offset, source: NestedScrollSource): Offset =
                if (available.y < 0 && pull.at > 0f) Offset(0f, pull.by(available.y / height) * height) else Offset.Zero

            override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource): Offset =
                if (available.y > 0 && source == NestedScrollSource.UserInput) Offset(0f, pull.by(available.y / height) * height) else Offset.Zero

            override suspend fun onPreFling(available: Velocity): Velocity {
                if (pull.at < 0.01f) return Velocity.Zero
                drop(available.y)
                return available
            }
        }
    }
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val most = maxHeight * 0.88f
        Box(
            Modifier.fillMaxSize().drawBehind { drawRect(Color.Black, alpha = 0.5f * (1f - pull.at)) }
                .tap(shrink = 1f, label = "Close", onTap = onClose),
        )
        // One surface with the edge of the screen: nothing around it, as it is no thing on the page but another one.
        val shape = RoundedCornerShape(topStart = 28.dp, topEnd = 28.dp)
        Column(
            Modifier
                .align(Alignment.BottomCenter)
                .graphicsLayer { translationY = size.height * pull.at }
                .onSizeChanged { height = it.height.coerceAtLeast(1) }
                .widthIn(max = 640.dp)
                .fillMaxWidth()
                .heightIn(max = most)
                .clip(shape)
                .background((if (colors.dark) Lit.Menu.look.fill else SolidColor(colors.sheet)))
                .solid()
                .then(pull.touched)
                .nestedScroll(nested)
                .draggable(rememberDraggableState { pull.by(it / height) }, Orientation.Vertical, onDragStopped = { drop(it) })
                .imePadding()
                .navigationBarsPadding()
                .padding(bottom = 10.dp),
        ) {
            Box(Modifier.fillMaxWidth().padding(top = 10.dp, bottom = 10.dp), Alignment.Center) {
                Box(Modifier.size(34.dp, 4.dp).clip(CircleShape).background(colors.faint.copy(alpha = 0.7f)))
            }
            content(current)
        }
    }
}
