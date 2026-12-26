package app.tive

import androidx.compose.foundation.Image
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.serialization.json.JsonPrimitive

/** A page that an agent has open on the computer, as it is right now. A finger there does what it does here. */
@Composable
fun LiveSheet(store: Store, id: String, close: () -> Unit) = Column(Modifier.fillMaxHeight(0.88f).padding(horizontal = 10.dp)) {
    val page = store.pages.firstOrNull { it.id == id }
    LaunchedEffect(page == null) { if (page == null) close() }
    val name = "page" to JsonPrimitive(id)
    fun go(to: String) = store.request("page_go", name, "to" to JsonPrimitive(to))
    Row(Modifier.fillMaxWidth().padding(bottom = 8.dp), verticalAlignment = Alignment.CenterVertically) {
        if (page?.back == true) RoundButton("back", "Back", size = 40.dp) { go("back") }
        Column(Modifier.weight(1f).padding(horizontal = 8.dp)) {
            Txt(page?.title?.ifEmpty { null } ?: "Page", size = 16.sp, lines = 1)
            Txt(page?.problem ?: page?.address.orEmpty().substringAfter("://"), size = 13.sp, color = colors.muted, lines = 1)
        }
        if (page?.loading == true) Working(Modifier.padding(end = 10.dp))
        RoundButton("reload", "Reload", size = 40.dp) { go("reload") }
    }
    val density = LocalDensity.current.density
    var room by remember { mutableStateOf(0 to 0) }
    LaunchedEffect(room, id, store.connected) {
        if (room.first == 0 || !store.connected) return@LaunchedEffect
        store.request(
            "page_view", name, "width" to JsonPrimitive((room.first / density).toInt()), "height" to JsonPrimitive((room.second / density).toInt()),
            "scale" to JsonPrimitive(density.coerceAtMost(2f)), "phone" to JsonPrimitive(true), "quality" to JsonPrimitive(60),
        )
    }
    DisposableEffect(id) {
        onDispose {
            store.request("page_leave", name)
            store.sight = null
        }
    }
    val sight = store.sight?.takeIf { it.page == id }
    // The next picture comes once this one is on the screen.
    LaunchedEffect(sight) { if (sight != null) store.request("page_got", name) }
    fun hand(way: String, at: Offset, vararg more: Pair<String, JsonPrimitive>) {
        val seen = store.sight ?: return
        store.request(
            "page_input", name, "do" to JsonPrimitive(way), "x" to JsonPrimitive(at.x / room.first * seen.width),
            "y" to JsonPrimitive(at.y / room.second * seen.height), *more,
        )
    }
    Box(
        Modifier.weight(1f).fillMaxWidth().clip(RoundedCornerShape(16.dp)).onSizeChanged { room = it.width to it.height }
            .pointerInput(id) { detectTapGestures { at -> hand("move", at); hand("down", at); hand("up", at) } }
            .pointerInput(id) {
                detectDragGestures { change, by ->
                    change.consume()
                    val back = -1f / density
                    hand("scroll", change.position, "dx" to JsonPrimitive(by.x * back), "dy" to JsonPrimitive(by.y * back))
                }
            },
        Alignment.Center,
    ) { if (sight != null) Image(sight.image, page?.title, Modifier.fillMaxSize(), contentScale = ContentScale.FillBounds) else Working() }
    var typed by remember { mutableStateOf("") }
    Row(Modifier.padding(vertical = 8.dp), Arrangement.spacedBy(6.dp), Alignment.CenterVertically) {
        val keys = KeyboardOptions(capitalization = KeyboardCapitalization.None)
        Field(typed, "Type into the page", Modifier.weight(1f), keys = keys) { typed = it }
        RoundButton("send", "Type it", size = 44.dp) {
            fun input(vararg what: Pair<String, JsonPrimitive>) = store.request("page_input", name, *what)
            if (typed.isEmpty()) input("do" to JsonPrimitive("key"), "key" to JsonPrimitive("enter"))
            else input("do" to JsonPrimitive("text"), "text" to JsonPrimitive(typed))
            typed = ""
        }
    }
}
