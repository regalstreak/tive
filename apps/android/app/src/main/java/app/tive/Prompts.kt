package app.tive

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

/** What one often says: to use, with its blanks filled in, and to change. With `fresh`, that text becomes a new one. */
@Composable
fun PromptsSheet(store: Store, fresh: String?, close: () -> Unit) {
    var editing by remember { mutableStateOf(fresh?.let { SavedPrompt(text = it) }) }
    var using by remember { mutableStateOf<SavedPrompt?>(null) }
    fun use(text: String) {
        draft.put(listOf(draft.text.trimEnd(), text).filter { it.isNotEmpty() }.joinToString("\n\n"))
        close()
    }
    val edited = editing
    val used = using
    when {
        edited != null -> Edit(store, edited) { if (fresh != null) close() else editing = null }
        used != null -> Blanks(used) { use(used.filled(it)) }
        else -> Column(Modifier.heightIn(max = 560.dp).padding(horizontal = 8.dp)) {
            SheetTitle("Saved prompts")
            if (store.prompts.isEmpty()) Txt(
                "Write {{like this}} where something else goes each time, and you are asked for it.",
                Modifier.padding(horizontal = 14.dp, vertical = 4.dp), color = colors.muted,
            )
            val list = rememberLazyListState()
            LazyColumn(Modifier.weight(1f, fill = false), list) {
                items(store.prompts, { it.id }) { one ->
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Box(Modifier.weight(1f)) {
                            Option(one.name, one.text.replace(Regex("\\s+"), " ").takeIf { it != one.name }.orEmpty()) {
                                if (one.blanks.isEmpty()) use(one.text) else using = one
                            }
                        }
                        RoundButton("edit", "Change ${one.name}", size = 44.dp, glyph = 16.dp, color = colors.faint) { editing = one }
                    }
                }
            }
            Option("New prompt", icon = "plus") { editing = SavedPrompt(text = draft.text.trim()) }
        }
    }
}

@Composable
private fun Edit(store: Store, one: SavedPrompt, onDone: () -> Unit) = Column(Modifier.padding(horizontal = 14.dp), Arrangement.spacedBy(12.dp)) {
    var name by remember { mutableStateOf(one.name) }
    var text by remember { mutableStateOf(one.text) }
    Txt(if (one.id.isEmpty()) "New prompt" else "Change prompt", size = 20.sp, weight = androidx.compose.ui.text.font.FontWeight.SemiBold)
    Field(name, "Name") { name = it }
    Field(text, "What to say, with {{blanks}}", single = false, lines = 5) { text = it }
    Row(Modifier.fillMaxWidth().padding(bottom = 8.dp), Arrangement.spacedBy(10.dp)) {
        if (one.id.isNotEmpty()) Pill("Remove", Modifier.weight(1f)) {
            store.request("prompt_remove", "prompt" to JsonPrimitive(one.id))
            onDone()
        }
        Pill("Save", Modifier.weight(1f), primary = true, enabled = text.isNotBlank()) {
            val prompt = mapOf("id" to one.id, "name" to name, "text" to text).mapValues { JsonPrimitive(it.value) }
            store.request("prompt_save", "prompt" to JsonObject(prompt))
            onDone()
        }
    }
}

@Composable
private fun Blanks(one: SavedPrompt, onUse: (Map<String, String>) -> Unit) = Column(
    Modifier.heightIn(max = 560.dp).verticalScroll(rememberScrollState()).padding(horizontal = 14.dp), Arrangement.spacedBy(12.dp),
) {
    val words = remember { mutableStateMapOf<String, String>() }
    Txt(one.name, size = 20.sp, weight = androidx.compose.ui.text.font.FontWeight.SemiBold, lines = 1)
    one.blanks.forEach { blank -> Field(words[blank].orEmpty(), blank, single = false) { words[blank] = it } }
    Pill("Use it", Modifier.fillMaxWidth().padding(bottom = 8.dp), primary = true, enabled = one.blanks.all { !words[it].isNullOrBlank() }) { onUse(words) }
}
