package app.tive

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
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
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
import kotlinx.coroutines.launch

/** What rises from the bottom, follows a finger, and goes where it is thrown. */
@Composable
fun <T : Any> SheetHost(sheet: T?, onClose: () -> Unit, content: @Composable (T) -> Unit) {
    val scope = rememberCoroutineScope()
    val focus = LocalFocusManager.current
    var shown by remember { mutableStateOf(sheet) }
    var height by remember { mutableIntStateOf(1) }
    // 1 is out of sight.
    val at = remember { bounded(1f) }
    LaunchedEffect(sheet) {
        if (sheet != null) {
            if (shown == null) at.snapTo(1f)
            shown = sheet
            focus.clearFocus()
            at.animateTo(0f, glide())
        } else {
            at.animateTo(1f, glide())
            shown = null
        }
    }
    // Made anew each time, so that it comes before those of the pages beneath.
    if (sheet != null) BackHandler(onBack = onClose)
    val current = shown ?: return
    fun move(by: Float): Float {
        val before = at.value
        val after = (before + by / height).coerceIn(0f, 1f)
        scope.launch { at.snapTo(after) }
        return (after - before) * height
    }
    fun drop(speed: Float) {
        if (speed > 900f || (speed > -900f && at.value > 0.35f)) onClose() else scope.launch { at.animateTo(0f, glide()) }
    }
    // A list inside gives the sheet what it has no use for.
    val nested = remember {
        object : NestedScrollConnection {
            override fun onPreScroll(available: Offset, source: NestedScrollSource): Offset =
                if (available.y < 0 && at.value > 0f) Offset(0f, move(available.y)) else Offset.Zero

            override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource): Offset =
                if (available.y > 0 && source == NestedScrollSource.UserInput) Offset(0f, move(available.y)) else Offset.Zero

            override suspend fun onPreFling(available: Velocity): Velocity {
                if (at.value == 0f) return Velocity.Zero
                drop(available.y)
                return available
            }
        }
    }
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val most = maxHeight * 0.88f
        Box(
            Modifier.fillMaxSize().background(Color.Black.copy(alpha = 0.55f * (1f - at.value)))
                .tap(shrink = 1f, label = "Close", onTap = onClose),
        )
        // Floats just off the edges of the screen.
        val shape = RoundedCornerShape(30.dp)
        Column(
            Modifier
                .align(Alignment.BottomCenter)
                .imePadding()
                .graphicsLayer { translationY = size.height * at.value }
                .onSizeChanged { height = it.height.coerceAtLeast(1) }
                .navigationBarsPadding()
                .padding(start = 8.dp, end = 8.dp, bottom = 6.dp)
                .widthIn(max = 640.dp)
                .fillMaxWidth()
                .heightIn(max = most)
                .shadow(28.dp, shape, clip = false)
                .lit(Lit.Menu, shape)
                .solid()
                .nestedScroll(nested)
                .draggable(rememberDraggableState { move(it) }, Orientation.Vertical, onDragStopped = { drop(it) })
                .padding(bottom = 8.dp),
        ) {
            Box(Modifier.fillMaxWidth().padding(top = 10.dp, bottom = 6.dp), Alignment.Center) {
                Box(Modifier.size(36.dp, 5.dp).clip(CircleShape).background(colors.active))
            }
            content(current)
        }
    }
}
