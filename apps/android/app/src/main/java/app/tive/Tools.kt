package app.tive

import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.selected
import androidx.compose.animation.animateContentSize
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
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
    val slide = remember { Slide() }
    slide.Follow(tool)
    Row(
        Modifier.fillMaxWidth().statusBarsPadding().padding(start = 6.dp, end = 10.dp, top = 6.dp, bottom = 8.dp)
            .then(slide.behind(Lit.Chosen.look, 13.dp)),
        Arrangement.spacedBy(3.dp), Alignment.CenterVertically,
    ) {
        RoundButton("back", "Back to the chat", size = 44.dp, onTap = onBack)
        Tool.entries.forEach { one ->
            val chosen = one == tool
            Row(
                slide.place(one).tap(label = one.title) { nav.show(one) }.semantics { selected = chosen }.heightIn(min = 44.dp).clip(RoundedCornerShape(12.dp))
                    .animateContentSize(glide()).padding(horizontal = 13.dp),
                Arrangement.spacedBy(7.dp), Alignment.CenterVertically,
            ) {
                Icon(one.icon, size = 18.dp, color = if (chosen) colors.text else colors.muted)
                if (chosen) Txt(one.title, weight = FontWeight.Medium, size = 15.sp, lines = 1)
            }
        }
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

/** Several things open in one tool, and a button for another. */
@Composable
fun <T> TabStrip(
    all: List<T>, chosen: T?, id: (T) -> Any, name: (T) -> String, closing: String,
    onChoose: (T) -> Unit, onClose: (T) -> Unit, onNew: () -> Unit, modifier: Modifier = Modifier,
) = Row(modifier, verticalAlignment = Alignment.CenterVertically) {
    val state = rememberLazyListState()
    val at = all.indexOf(chosen)
    LaunchedEffect(at, all.size) { if (at >= 0) state.animateScrollToItem(at) }
    val slide = remember { Slide() }
    slide.Follow(chosen?.let(id))
    LazyRow(Modifier.weight(1f, fill = false).then(slide.behind(Lit.Chosen.look, 12.dp)), state, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        items(all, id) { one ->
            val isChosen = one == chosen
            Row(
                slide.place(id(one)).tap { onChoose(one) }.semantics { selected = isChosen }.height(44.dp).widthIn(max = 170.dp).clip(RoundedCornerShape(11.dp))
                    .animateContentSize(glide())
                    .padding(start = 12.dp, end = if (isChosen) 2.dp else 12.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                val color = if (isChosen) colors.text else colors.muted
                Txt(name(one), Modifier.weight(1f, fill = false), size = 14.sp, color = color, weight = FontWeight.Medium, lines = 1)
                if (isChosen) RoundButton("close", closing, size = 32.dp, glyph = 12.dp, color = colors.faint) { onClose(one) }
            }
        }
    }
    RoundButton("plus", "New tab", size = 36.dp, glyph = 17.dp, onTap = onNew)
}
