package app.tive

import androidx.compose.animation.core.AnimationState
import androidx.compose.animation.core.animateTo
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.layout.layout
import kotlin.math.roundToInt
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch

/**
 * Keeps what is read where it is. The chat hangs from its end, so whatever grows
 * in it pushes up all that is above, unless the list moves along.
 */
class Steady(private val list: LazyListState, private val scope: CoroutineScope) {
    /** The end is what is looked at, and stays in sight. */
    var following by mutableStateOf(true)
    private var settling: Job? = null

    val atEnd get() = list.firstVisibleItemIndex == 0 && list.firstVisibleItemScrollOffset < 80

    /** Something is opened or closed by hand, and that is now what is looked at. */
    fun hold() {
        following = false
        settling?.cancel()
        settling = scope.launch {
            delay(700)
            if (!list.isScrollInProgress) following = atEnd
        }
    }

    fun grew(key: Any, by: Int) {
        if (following || by == 0) return
        // What is further down than the screen pushes nothing on it.
        if (list.layoutInfo.visibleItemsInfo.none { it.key == key && it.index >= list.firstVisibleItemIndex }) return
        if (list.isScrollInProgress) {
            // Asking for a place would take it from the finger.
            list.dispatchRawDelta(by.toFloat())
        } else {
            list.requestScrollToItem(list.firstVisibleItemIndex, list.firstVisibleItemScrollOffset + by)
        }
    }
}

/** A row of the chat. Its height changes only together with the place of the list. */
@Composable
fun Grows(key: Any, steady: Steady, smooth: Boolean, modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    var wanted by remember { mutableIntStateOf(-1) }
    var height by remember { mutableIntStateOf(-1) }
    LaunchedEffect(steady) {
        fun become(next: Int) {
            val by = next - height
            height = next
            steady.grew(key, by)
        }
        snapshotFlow { wanted }.collectLatest { to ->
            when {
                to < 0 || to == height -> {}
                height < 0 -> height = to
                smooth -> AnimationState(height.toFloat()).animateTo(to.toFloat(), glide()) { become(value.roundToInt()) }
                else -> become(to)
            }
        }
    }
    Box(
        modifier.clipToBounds().layout { inner, room ->
            val placed = inner.measure(room)
            wanted = placed.height
            layout(placed.width, if (height < 0) placed.height else height) { placed.place(0, 0) }
        },
    ) { content() }
}
