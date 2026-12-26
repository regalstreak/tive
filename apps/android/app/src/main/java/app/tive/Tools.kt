package app.tive

import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.selected
import androidx.compose.animation.animateContentSize
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/** The tabs of the Mac app's side panel. */
enum class Tool(val icon: String, val title: String) {
    Changes("changes", "Changes"),
    Files("folder", "Files"),
    Browser("globe", "Browser"),
    Terminal("terminal", "Terminal"),
}

@Composable
fun ToolsPage(store: Store, nav: Navigator, tool: Tool, onBack: () -> Unit) = Column(Modifier.fillMaxSize()) {
    Row(Modifier.fillMaxWidth().statusBarsPadding().padding(start = 4.dp, end = 10.dp), verticalAlignment = Alignment.CenterVertically) {
        RoundButton("back", "Back to the chat", onTap = onBack)
        MarkTabs(Tool.entries, tool, { it.icon }, { it.title }) { nav.show(it) }
    }
    Swap(tool, Modifier.weight(1f), at = { it.ordinal }) { shown ->
        when (shown) {
            Tool.Changes -> ChangesPage(store)
            Tool.Files -> FilesPage(store, nav)
            Tool.Browser -> WebPage(store, nav)
            Tool.Terminal -> TerminalPage(store, nav)
        }
    }
}

/** Tabs that are only a mark, except for the chosen one, which says its name. */
@Composable
fun <T : Any> MarkTabs(
    all: List<T>, chosen: T?, icon: (T) -> String, name: (T) -> String, modifier: Modifier = Modifier,
    faint: (T) -> Boolean = { false }, onChoose: (T) -> Unit,
) {
    val slide = remember { Slide() }
    slide.Follow(chosen)
    Row(modifier.then(slide.behind(Lit.Row.look, 11.dp)), Arrangement.spacedBy(2.dp)) {
        all.forEach { one ->
            val on = one == chosen
            // Touched over more than is drawn.
            Box(Modifier.tap(label = name(one)) { onChoose(one) }.semantics { selected = on }.height(48.dp), Alignment.Center) {
                Row(
                    slide.place(one).height(34.dp).animateContentSize(glide()).padding(horizontal = if (on) 12.dp else 13.dp),
                    Arrangement.spacedBy(7.dp), Alignment.CenterVertically,
                ) {
                    Icon(icon(one), size = 18.dp, color = if (on) colors.text else if (faint(one)) colors.faint else colors.muted)
                    if (on) Txt(name(one), weight = FontWeight.Medium, size = 14.5.sp, lines = 1)
                }
            }
        }
    }
}

/** A tab that opens into what is below it: round at the top, and flaring outwards where it meets the page. */
private fun DrawScope.drawTab(color: Color, at: Rect) {
    val round = 2 * 10.dp.toPx()
    val flare = 2 * 9.dp.toPx()
    drawPath(Path().apply {
        moveTo(at.left - flare / 2, at.bottom)
        arcTo(Rect(at.left - flare, at.bottom - flare, at.left, at.bottom), 90f, -90f, false)
        arcTo(Rect(at.left, at.top, at.left + round, at.top + round), 180f, 90f, false)
        arcTo(Rect(at.right - round, at.top, at.right, at.top + round), 270f, 90f, false)
        arcTo(Rect(at.right, at.bottom - flare, at.right + flare, at.bottom), 180f, -90f, false)
        close()
    }, color)
}

/** Several things open in one tool, and a button for another. What is below is as black as the chosen tab. */
@Composable
fun <T> TabStrip(
    all: List<T>, chosen: T?, id: (T) -> Any, name: (T) -> String, closing: String,
    onChoose: (T) -> Unit, onClose: (T) -> Unit, onNew: () -> Unit, modifier: Modifier = Modifier,
) = Row(modifier.height(38.dp), verticalAlignment = Alignment.CenterVertically) {
    val state = rememberLazyListState()
    val at = all.indexOf(chosen)
    LaunchedEffect(at, all.size) { if (at >= 0) state.animateScrollToItem(at) }
    val slide = remember { Slide() }
    slide.Follow(chosen?.let(id))
    val page = colors.canvas
    LazyRow(
        Modifier.weight(1f, fill = false).then(slide.behind { drawTab(page, it) }), state,
        contentPadding = PaddingValues(horizontal = 12.dp),
    ) {
        items(all, id) { one ->
            val isChosen = one == chosen
            Row(
                slide.place(id(one)).tap(shrink = 1f) { onChoose(one) }.semantics { selected = isChosen }.height(38.dp).widthIn(max = 180.dp)
                    .animateContentSize(glide())
                    .padding(start = 14.dp, end = if (isChosen) 4.dp else 14.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                val color = if (isChosen) colors.text else colors.muted
                Txt(name(one), Modifier.weight(1f, fill = false), size = 13.5.sp, color = color, weight = FontWeight.Medium, lines = 1)
                if (isChosen) Box(Modifier.tap(label = closing) { onClose(one) }.size(32.dp, 38.dp), Alignment.Center) {
                    Icon("close", size = 11.dp, color = colors.muted)
                }
            }
        }
    }
    Box(Modifier.tap(label = "New tab", shrink = 0.9f, onTap = onNew).size(44.dp, 38.dp), Alignment.Center) { Icon("plus", size = 16.dp, color = colors.soft) }
}
