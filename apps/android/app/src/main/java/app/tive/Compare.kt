package app.tive

import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

/** Which agents do what is typed, each in a copy of the project. The user keeps the best. */
@Composable
fun CompareSheet(store: Store, close: () -> Unit) = Column(Modifier.padding(horizontal = 8.dp)) {
    val chosen = remember { mutableStateListOf<String>() }
    SheetTitle("Give it to several agents")
    Txt("Each works in a copy of the project. You keep the best one.", Modifier.padding(horizontal = 14.dp, vertical = 4.dp), color = colors.muted)
    store.agents.filter { it.problem == null }.forEach { agent ->
        Option(agent.name, icon = "agent-${agent.id}", chosen = agent.id in chosen) {
            if (!chosen.remove(agent.id)) chosen.add(agent.id)
        }
    }
    Pill(if (chosen.size < 2) "Choose at least two" else "Start ${chosen.size} agents", Modifier.fillMaxWidth().padding(8.dp), primary = true, enabled = chosen.size > 1) {
        val agents = JsonArray(chosen.map { JsonObject(mapOf("agent" to JsonPrimitive(it))) })
        store.command("compare", "text" to JsonPrimitive(draft.text.trim()), "agents" to agents)
        draft.put("")
        close()
    }
}
