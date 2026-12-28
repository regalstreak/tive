package app.tive

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonPrimitive

private fun solid(color: Int) = Color(color or (0xff shl 24))

/** Colors for terminals. They are the same on all devices. */
@Composable
fun LooksSheet(store: Store, dark: Boolean, close: () -> Unit) {
    LaunchedEffect(Unit) { store.request("looks") }
    var query by remember { mutableStateOf("") }
    val used = if (dark) store.lookDark else store.lookLight
    fun use(name: String?) {
        store.request("look_use", "name" to (name?.let(::JsonPrimitive) ?: JsonNull), "dark" to JsonPrimitive(dark))
        close()
    }
    Column(Modifier.fillMaxHeight(0.8f).padding(horizontal = 8.dp)) {
        SheetTitle(if (dark) "Terminal in the dark" else "Terminal in the light")
        Search(query, Modifier.padding(6.dp), "Search themes") { query = it }
        val all = store.looks
        if (all == null) return@Column Box(Modifier.fillMaxWidth().padding(32.dp), Alignment.Center) { Working() }
        val found = remember(all, query) { all.filter { it.isDark == dark && query.lowercase() in it.name.lowercase() } }
        LazyColumn {
            if (query.isBlank()) item { Option("Tive", "The usual colours", chosen = used == null) { use(null) } }
            items(found, { it.name }) { look ->
                Row(
                    Modifier.fillMaxWidth().press { use(look.name) }.padding(horizontal = 14.dp, vertical = 8.dp),
                    Arrangement.spacedBy(13.dp), Alignment.CenterVertically,
                ) {
                    Row(
                        Modifier.clip(RoundedCornerShape(9.dp)).background(solid(look.background)).padding(horizontal = 9.dp, vertical = 10.dp),
                        Arrangement.spacedBy(4.dp),
                    ) { (1..6).forEach { Box(Modifier.size(9.dp).clip(CircleShape).background(solid(look.ansi.getOrElse(it) { 0 }))) } }
                    Txt(look.name, Modifier.weight(1f), size = 16.sp, lines = 1)
                    if (used?.name == look.name) Icon("check", size = 20.dp, color = colors.accent)
                }
            }
        }
    }
}
