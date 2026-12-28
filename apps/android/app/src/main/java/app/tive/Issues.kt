package app.tive

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import kotlinx.serialization.json.JsonPrimitive

/** Issues of the project: one becomes the message, to be read and changed before it is sent. */
@Composable
fun IssuesSheet(store: Store, close: () -> Unit) {
    LaunchedEffect(Unit) {
        store.issues = null
        store.request("issues", "sid" to JsonPrimitive(store.open.orEmpty()))
    }
    var query by remember { mutableStateOf("") }
    val all = store.issues
    Column(Modifier.heightIn(max = 620.dp).padding(horizontal = 8.dp)) {
        SheetTitle("Issues")
        when {
            all == null -> Box(Modifier.fillMaxWidth().padding(32.dp), Alignment.Center) { Working() }
            all.isEmpty() -> Txt(store.issuesProblem ?: "There are no open issues", Modifier.padding(14.dp), color = colors.muted)
            else -> {
                if (all.size > 8) Search(query, Modifier.padding(6.dp), "Search issues") { query = it }
                val found = all.filter { query.isBlank() || query.lowercase() in "#${it.number} ${it.title} ${it.labels} ${it.by}".lowercase() }
                LazyColumn(Modifier.weight(1f, fill = false)) {
                    items(found, { it.number }) { one ->
                        val about = listOfNotNull("#${one.number}", one.at?.let { ago(it.toDouble()) }, one.labels.joinToString(", ").ifEmpty { null })
                        Option(one.title, about.joinToString(" · ")) {
                            draft.put(listOf(draft.text.trimEnd(), one.task).filter { it.isNotEmpty() }.joinToString("\n\n"))
                            close()
                        }
                    }
                }
            }
        }
    }
}
