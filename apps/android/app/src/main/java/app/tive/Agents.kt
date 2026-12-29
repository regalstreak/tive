package app.tive

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.serialization.json.JsonPrimitive

/** Agents that can be added to the computer: from the list of those that speak ACP, or by a command. */
@Composable
fun NewAgentSheet(store: Store) = Column(Modifier.fillMaxHeight(0.88f).padding(horizontal = 8.dp)) {
    LaunchedEffect(Unit) { store.request("agent_registry") }
    var query by remember { mutableStateOf("") }
    val context = LocalContext.current
    fun ask(name: String, runs: String, add: () -> Unit) {
        val facts = listOf(Triple("It runs", runs, true))
        store.questions += Question("Add $name?", "It runs on your computer, and can do there what you let agents do.", "Add", facts = facts, kind = Question.Kind.Link, onYes = add)
    }
    SheetTitle("Add an agent")
    Search(query, Modifier.padding(6.dp), "Search, or type a command such as: my-agent acp") { query = it }
    val all = store.registry
    val typed = query.trim()
    val found = all.orEmpty().filter { typed.lowercase() in it.name.lowercase() || typed.lowercase() in it.about.lowercase() }
    LazyColumn(Modifier.weight(1f)) {
        if (' ' in typed || (typed.isNotEmpty() && all != null && found.isEmpty())) item {
            Option("Add by this command", typed, "terminal") { ask(typed.substringBefore(' ').substringAfterLast('/'), typed) { store.request("agent_add", "command" to JsonPrimitive(typed)) } }
        }
        if (all == null) item { Box(Modifier.fillMaxWidth().padding(32.dp), Alignment.Center) { Working() } }
        store.registryProblem?.let { why -> item { Txt("The list could not be loaded: $why", Modifier.padding(14.dp), color = colors.muted) } }
        items(found, { it.id }) { agent ->
            Row(Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 10.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Txt(agent.name, size = 16.sp, lines = 1)
                    Txt(agent.needs ?: agent.about, size = 13.5.sp, color = colors.muted, lines = 2)
                    val under = listOfNotNull(agent.runs, agent.license).joinToString("  ·  ")
                    if (under.isNotEmpty()) Txt(under, size = 12.5.sp, color = colors.faint, lines = 1)
                }
                val runs = agent.runs
                when {
                    agent.added && !agent.newer -> Txt("Added", size = 14.sp, color = colors.muted)
                    runs != null -> Pill(if (agent.newer) "Update" else "Add", height = 36.dp) { ask(agent.name, runs) { store.request("agent_add", "entry" to agent.entry) } }
                    agent.site != null -> Pill("Website", height = 36.dp) { webLink(agent.site)?.let { openLink(context, it) } }
                }
            }
        }
    }
}
