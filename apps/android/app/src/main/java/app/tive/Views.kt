package app.tive

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonPrimitive

/** Views of plugins, and what there is to open. */
@Composable
fun ViewsPage(store: Store, nav: Navigator) {
    LaunchedEffect(store.connected) { if (store.connected) store.request("plugin_gallery", "look" to JsonPrimitive(true)) }
    val views = store.ownViews
    val chosen = store.view
    Column(Modifier.fillMaxSize().imePadding()) {
        if (views.isNotEmpty()) TabStrip(
            views, chosen, { it.id }, { it.title }, "Close this view",
            onChoose = { store.chooseView(it.id) },
            onClose = { view ->
                val at = views.indexOf(view)
                store.chooseView((views.getOrNull(at + 1) ?: views.getOrNull(at - 1))?.id)
                store.closeView(view.id, view.title)
            },
            onNew = { store.chooseView(null) }, Modifier.padding(bottom = 4.dp),
        )
        Swap(chosen?.id, Modifier.weight(1f), at = { id -> views.indexOfFirst { it.id == id }.let { if (it < 0) views.size else it } }) { id ->
            if (id == null) Launcher(store, nav) else One(store, nav, id)
        }
    }
}

@Composable
private fun One(store: Store, nav: Navigator, id: String) {
    val held = remember(id) { store.held.getOrPut(id) { Held(store, nav, id) } }
    // The computer only sends what someone sees.
    DisposableEffect(id, store.current) {
        store.watch(id)
        onDispose { store.watch(null, instead = id) }
    }
    val view = store.views.firstOrNull { it.id == id }
    val rests = store.plugins.firstOrNull { it.id == view?.plugin && (it.state == "new" || it.state == "off") }
    if (rests != null) return Rests(store, rests)
    Column(Modifier.fillMaxSize()) {
        view?.problem?.let { Problem(store, nav, view, it) }
        val tree = store.trees[id]
        val menu = tree?.parts("menu").orEmpty()
        // What it offers as a whole.
        if (menu.isNotEmpty()) RoundButton("more", "What it offers", Modifier.align(Alignment.End).padding(end = 6.dp), size = 34.dp, glyph = 17.dp) { held.menu(view?.title.orEmpty(), menu) }
        Box(Modifier.weight(1f).fillMaxWidth()) {
            if (tree != null) ViewTree(held, tree)
            else if (!store.connected) Offline(store, Modifier.align(Alignment.Center))
            else if (view?.problem == null) Working(Modifier.align(Alignment.Center))
        }
    }
}

/** Nothing of it runs: the user has not allowed it, or switched it off. */
@Composable
private fun Rests(store: Store, plugin: Plugin) = Box(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(8.dp)) {
    if (plugin.state == "new") PluginRow(plugin.icon, plugin.name, plugin.question, whole = true) { Pill("Allow", primary = true, height = 38.dp) { store.allow(plugin) } }
    else PluginRow(plugin.icon, plugin.name, "It is switched off") {
        Pill("Switch on", height = 38.dp) { store.request("plugin_set", "plugin" to JsonPrimitive(plugin.id), "on" to JsonPrimitive(true)) }
    }
}

@Composable
private fun Problem(store: Store, nav: Navigator, view: PluginView, why: String) =
    Column(Modifier.padding(horizontal = 14.dp, vertical = 6.dp).fillMaxWidth().lit(Lit.Card, RoundedCornerShape(16.dp)).padding(14.dp), Arrangement.spacedBy(12.dp)) {
        Txt(why, size = 13.5.sp, color = colors.removed, lines = 7)
        Row(Modifier, Arrangement.spacedBy(8.dp)) {
            Pill("Start again", height = 38.dp) { store.request("plugin_restart", "plugin" to JsonPrimitive(view.plugin)) }
            if (store.plugins.any { it.id == view.plugin && it.folder != null }) Pill("Have it fixed", height = 38.dp) {
                draft.put("Fix the Tive block “${view.plugin}”: $why")
                nav.place = null
            }
        }
    }

/** `whole`: what is said has to be read, so none of it is cut off. */
@Composable
fun PluginRow(icon: String, title: String, detail: String, modifier: Modifier = Modifier, whole: Boolean = false, end: @Composable () -> Unit = {}) = Row(
    modifier.fillMaxWidth().padding(horizontal = 10.dp, vertical = 9.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically,
) {
    Box(Modifier.size(42.dp).lit(Lit.Button, RoundedCornerShape(13.dp)), Alignment.Center) { Icon(icon.ifEmpty { "puzzle" }, size = 20.dp, color = colors.text) }
    Column(Modifier.weight(1f)) {
        Txt(title, size = 16.sp, weight = FontWeight.Medium, lines = 1)
        if (detail.isNotEmpty()) Txt(detail, size = 13.5.sp, color = colors.muted, lines = if (whole) Int.MAX_VALUE else 6)
    }
    end()
}

@Composable
private fun Title(text: String) = Txt(
    text, Modifier.padding(start = 10.dp, top = 18.dp, bottom = 5.dp).semantics { heading() }, size = 13.5.sp, color = colors.muted, weight = FontWeight.Medium,
)

/** What there is to open, to allow and to get. */
@Composable
private fun Launcher(store: Store, nav: Navigator) {
    if (!store.connected && store.plugins.isEmpty()) return Offline(store)
    val here = store.plugins.filter { it.project == null || it.project == store.meta.cwd }
    val ready = here.filter { it.state == "on" }.flatMap { plugin -> plugin.views.filter { !it.hidden }.map { plugin to it } }
    val asking = here.filter { it.state == "new" || it.state == "broken" }
    val more = store.gallery.filter { ours -> store.plugins.none { it.id == ours.id } }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(8.dp, 0.dp, 8.dp, 40.dp)) {
        if (asking.isNotEmpty()) item { Title("New") }
        items(asking, { "asks ${it.id}" }) { plugin ->
            if (plugin.state == "new") {
                PluginRow(plugin.icon, plugin.name, plugin.question, whole = true) {
                    Pill("Allow", primary = true, height = 38.dp) { store.allow(plugin) }
                }
            } else PluginRow(plugin.icon, plugin.name, plugin.problem.orEmpty()) {
                Pill("Fix", height = 38.dp) {
                    draft.put("Fix the Tive block “${plugin.id}”: ${plugin.problem}")
                    nav.place = null
                }
            }
        }
        val newer = here.filter { it.newer }
        if (newer.isNotEmpty()) item { Title("There is something newer") }
        items(newer, { "newer ${it.id}" }) { plugin ->
            PluginRow(plugin.icon, plugin.name, plugin.from?.let { "From $it" }.orEmpty()) {
                Pill("Update", height = 38.dp) { store.request("plugin_update", "plugin" to JsonPrimitive(plugin.id)) }
            }
        }
        item { Title("Open") }
        items(ready, { (plugin, view) -> "${plugin.id} ${view.name}" }) { (plugin, view) ->
            PluginRow(view.icon.ifEmpty { plugin.icon }, view.title.ifEmpty { plugin.name }, plugin.description, Modifier.press {
                store.command("view_open", "plugin" to JsonPrimitive(plugin.id), "name" to JsonPrimitive(view.name))
            })
        }
        item {
            PluginRow("sparkle", "Make your own", "Say what you want to see, and an agent builds it", Modifier.press {
                draft.put("Make a Tive block (see `tive block guide`) that shows ")
                nav.place = null
            })
        }
        if (more.isNotEmpty()) item { Title("More to get") }
        items(more, { "get ${it.id}" }) { plugin ->
            PluginRow(plugin.icon, plugin.name, plugin.description + plugin.from?.let { " · From $it" }.orEmpty()) { Pill("Get", height = 38.dp) { store.request("plugin_get", "plugin" to JsonPrimitive(plugin.id)) } }
        }
    }
}

/** What the user is asked before anything of it runs. */
private val Plugin.question get() = "$asks${if (by.isEmpty()) "" else " By $by."} $description"

/** Says yes to what was asked, and to no more. */
private fun Store.allow(plugin: Plugin) =
    request("plugin_set", "plugin" to JsonPrimitive(plugin.id), "allowed" to JsonPrimitive(true), "may" to (plugin.may ?: JsonNull))

/** In the settings. */
@Composable
fun PluginSettings(store: Store) = Card(Modifier.fillMaxWidth()) {
    Column {
        store.plugins.forEachIndexed { ix, plugin ->
            if (ix > 0) Rule(16.dp)
            val isNew = plugin.state == "new"
            PluginRow(plugin.icon, plugin.name, if (plugin.state == "broken") plugin.problem.orEmpty() else if (isNew) plugin.question else plugin.description, Modifier.padding(horizontal = 4.dp), whole = isNew) {
                fun set(what: String, on: Boolean) = store.request("plugin_set", "plugin" to JsonPrimitive(plugin.id), what to JsonPrimitive(on))
                if (isNew) Pill("Allow", height = 36.dp) { store.allow(plugin) }
                else Toggle(plugin.state == "on", plugin.name) { set("on", it) }
            }
        }
    }
}

/** What an item offers, from the bottom. */
@Composable
fun MenuSheet(sheet: Sheet.Menu, close: () -> Unit) {
    // The one that asked whether it is meant.
    var asked by remember { mutableStateOf<Part?>(null) }
    LazyColumn(Modifier.padding(horizontal = 8.dp)) {
        if (sheet.title.isNotEmpty()) item { SheetTitle(sheet.title) }
        items(sheet.items) { item ->
            val asks = asked === item
            val tint = if (item.flag("danger") || asks) colors.removed else null
            Option(item.text(if (asks) "confirm" else "title"), item.text("detail"), item.some("icon"), item.flag("chosen"), tint) {
                if (item.some("confirm") != null && !asks) asked = item else {
                    close()
                    sheet.pick(item)
                }
            }
        }
    }
}
