package app.tive

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.runtime.key
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.selected
import androidx.compose.animation.animateContentSize
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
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
    Plugins("puzzle", "Plugins"),
}

@Composable
fun ToolsPage(store: Store, nav: Navigator, tool: Tool, onBack: () -> Unit) = Column(Modifier.fillMaxSize()) {
    Row(Modifier.fillMaxWidth().statusBarsPadding().padding(start = 4.dp, end = 10.dp), verticalAlignment = Alignment.CenterVertically) {
        RoundButton("back", "Back to the chat", onTap = onBack)
        Box(Modifier.weight(1f).horizontalScroll(rememberScrollState())) {
            MarkTabs(Tool.entries, tool, { it.icon }, { it.title }, onHold = { nav.sheet = Sheet.Open }) { nav.show(it) }
        }
        Opened(store, nav)
    }
    Swap(tool, Modifier.weight(1f), at = { it.ordinal }) { shown ->
        when (shown) {
            Tool.Changes -> ChangesPage(store)
            Tool.Files -> FilesPage(store, nav)
            Tool.Browser -> WebPage(store, nav)
            Tool.Terminal -> TerminalPage(store, nav)
            Tool.Plugins -> ViewsPage(store, nav)
        }
    }
}

/** Tabs that are only a mark, except for the chosen one, which says its name. */
@Composable
fun <T : Any> MarkTabs(
    all: List<T>, chosen: T?, icon: (T) -> String, name: (T) -> String, modifier: Modifier = Modifier,
    faint: (T) -> Boolean = { false }, id: (T) -> Any = { it }, onHold: (() -> Unit)? = null, onChoose: (T) -> Unit,
) {
    val slide = remember { Slide() }
    slide.Follow(chosen?.let(id))
    Row(modifier.then(slide.behind(Lit.Row.look, 11.dp)), Arrangement.spacedBy(2.dp)) {
        all.forEach { one ->
            val on = id(one) == chosen?.let(id)
            // Touched over more than is drawn.
            // In a narrow place they scroll, and the chosen one is to be seen.
            val sight = remember { BringIntoViewRequester() }
            LaunchedEffect(on) { if (on) { kotlinx.coroutines.delay(220); sight.bringIntoView() } }
            Box(Modifier.bringIntoViewRequester(sight).tap(label = name(one), onHold = onHold) { onChoose(one) }.semantics { selected = on }.height(48.dp), Alignment.Center) {
                Row(
                    slide.place(id(one)).height(34.dp).animateContentSize(glide()).padding(horizontal = if (on) 12.dp else 13.dp),
                    Arrangement.spacedBy(7.dp), Alignment.CenterVertically,
                ) {
                    Icon(icon(one), size = 18.dp, color = if (on) colors.text else if (faint(one)) colors.faint else colors.muted)
                    if (on) Txt(name(one), weight = FontWeight.Medium, size = 14.5.sp, lines = 1)
                }
            }
        }
    }
}

/** What there is to choose from within one tool: things that are open, which can be closed, and a button for another. Only words, as the tool itself is chosen among tabs with a mark. */
@Composable
fun <T> TabStrip(
    all: List<T>, chosen: T?, id: (T) -> Any, name: (T) -> String, closing: String?,
    onChoose: (T) -> Unit, onClose: (T) -> Unit, onNew: (() -> Unit)?, modifier: Modifier = Modifier,
) = Row(modifier.height(40.dp), verticalAlignment = Alignment.CenterVertically) {
    val slide = remember { Slide() }
    slide.Follow(chosen?.let(id))
    val sight = remember { BringIntoViewRequester() }
    LaunchedEffect(chosen?.let(id), all.size) {
        // It has no place before it is drawn.
        withFrameNanos {}
        sight.bringIntoView()
    }
    Row(
        Modifier.weight(1f, fill = false).horizontalScroll(rememberScrollState()).padding(horizontal = 12.dp).then(slide.behind(Lit.Row.look, 10.dp)),
        Arrangement.spacedBy(2.dp),
    ) {
        all.forEach { one ->
            val isChosen = one == chosen
            key(id(one)) {
                Box(
                    Modifier.then(if (isChosen) Modifier.bringIntoViewRequester(sight) else Modifier).tap { onChoose(one) }
                        .semantics { selected = isChosen }.height(40.dp),
                    Alignment.Center,
                ) {
                    val closes = isChosen && closing != null
                    Row(
                        slide.place(id(one)).height(30.dp).widthIn(max = 180.dp).animateContentSize(glide())
                            .padding(start = 12.dp, end = if (closes) 2.dp else 12.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        val color = if (isChosen) colors.text else colors.muted
                        Txt(name(one), Modifier.weight(1f, fill = false), size = 13.sp, color = color, weight = FontWeight.Medium, lines = 1)
                        if (closes) Box(Modifier.tap(label = closing) { onClose(one) }.size(30.dp), Alignment.Center) {
                            Icon("close", size = 10.dp, color = colors.muted)
                        }
                    }
                }
            }
        }
    }
    if (onNew != null) Box(Modifier.tap(label = "New tab", shrink = 0.9f, onTap = onNew).size(44.dp, 40.dp), Alignment.Center) { Icon("plus", size = 16.dp, color = colors.soft) }
}
