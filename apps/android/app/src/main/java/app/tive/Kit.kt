package app.tive

import androidx.compose.animation.animateContentSize
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonPrimitive

/** The MCP servers and skills of all agents. */
@Composable
fun KitSettings(store: Store, nav: Navigator) {
    LaunchedEffect(store.connected) { if (store.connected) store.request("kit") }
    val kit = store.kit ?: return
    fun names(ids: List<String>) = ids.joinToString(", ") { id -> store.agents.firstOrNull { it.id == id }?.name ?: id }
    Heading("MCP servers and skills")
    Card(Modifier.fillMaxWidth()) {
        Column {
            kit.servers.forEach { server ->
                KitLine(server.name, names(server.agents), "puzzle") { nav.sheet = Sheet.Server(server.name) }
                Rule(INSET)
            }
            KitLine("Add an MCP server", "For all your agents at once", "plus") { nav.sheet = Sheet.Server(null) }
            if (kit.skills.isNotEmpty()) {
                Rule(INSET)
                KitLine(if (kit.skills.size == 1) "1 skill" else "${kit.skills.size} skills", "What your agents know how to do", "spark") { nav.sheet = Sheet.Skills }
            }
        }
    }
    kit.problems.forEach { (agent, why) ->
        Txt("${names(listOf(agent))}: $why", Modifier.padding(horizontal = 16.dp, vertical = 6.dp), size = 13.sp, color = colors.faint)
    }
}

@Composable
private fun KitLine(title: String, detail: String, icon: String, onTap: () -> Unit) = Row(
    Modifier.fillMaxWidth().press(onTap = onTap).heightIn(min = 60.dp).padding(horizontal = 16.dp, vertical = 10.dp),
    Arrangement.spacedBy(14.dp), Alignment.CenterVertically,
) {
    Icon(icon, size = 20.dp, color = colors.muted)
    Column(Modifier.weight(1f)) {
        Txt(title, size = 16.sp, lines = 1)
        Txt(detail, size = 13.5.sp, color = colors.muted, lines = 1)
    }
    Icon("right", size = 15.dp, color = colors.faint)
}

/** Which agents have a server. A new one has a name, and an address or a command. */
@Composable
fun ServerSheet(store: Store, known: String?, close: () -> Unit) = Column(Modifier.padding(horizontal = 14.dp), Arrangement.spacedBy(10.dp)) {
    val kit = store.kit ?: return@Column
    val server = kit.servers.firstOrNull { it.name == known }
    var name by remember { mutableStateOf(known.orEmpty()) }
    var at by remember { mutableStateOf("") }
    val chosen = remember { mutableStateListOf<String>().apply { addAll(server?.agents ?: kit.can) } }
    var sure by remember { mutableStateOf(false) }
    Txt(known ?: "New MCP server", size = 20.sp, weight = FontWeight.SemiBold)
    if (server != null) Txt(server.says, color = colors.muted, lines = 2)
    else {
        Field(name, "Name") { name = it }
        Field(at, "https://… or a command") { at = it }
    }
    Column(Modifier.offset(x = (-6).dp)) {
        store.agents.filter { it.id in kit.can }.forEach { agent ->
            Option(agent.name, icon = "agent-${agent.id}", chosen = agent.id in chosen) { if (!chosen.remove(agent.id)) chosen.add(agent.id); sure = false }
        }
    }
    val removes = server != null && chosen.isEmpty()
    val label = if (server == null) "Add" else if (!removes) "Save" else if (sure) "Tap again to remove it" else "Remove it from all"
    val can = if (server == null) name.isNotBlank() && at.isNotBlank() && chosen.isNotEmpty() else chosen.toSet() != server.agents.toSet()
    Pill(label, Modifier.fillMaxWidth(), primary = true, enabled = can) {
        if (removes && !sure) { sure = true; return@Pill }
        val agents = JsonArray(chosen.map(::JsonPrimitive))
        if (server == null) store.request("kit_set", "name" to JsonPrimitive(name.trim()), "at" to JsonPrimitive(at.trim()), "agents" to agents)
        else store.request("kit_set", "name" to JsonPrimitive(server.name), "agents" to agents)
        close()
    }
    Txt("It counts for chats that start from now on", Modifier.padding(bottom = 8.dp), size = 13.sp, color = colors.faint)
}

@Composable
fun SkillsSheet(store: Store) = Column(Modifier.heightIn(max = 620.dp).padding(horizontal = 8.dp)) {
    SheetTitle("Skills")
    // The one whose agents are chosen.
    var open by remember { mutableStateOf<String?>(null) }
    LazyColumn(Modifier.weight(1f, fill = false)) {
        items(store.kit?.skills.orEmpty(), { it.name }) { skill ->
            Column(Modifier.fillMaxWidth().animateContentSize(glide()).press { open = skill.name.takeIf { it != open } }.padding(vertical = 9.dp), Arrangement.spacedBy(2.dp)) {
                val who = if (skill.shared) "Shared" else skill.agents.joinToString(", ") { id -> store.agents.firstOrNull { it.id == id }?.name ?: id }
                Row(Modifier.padding(horizontal = 14.dp), Arrangement.spacedBy(8.dp)) {
                    Txt(skill.name, Modifier.weight(1f), size = 16.sp, lines = 1)
                    Txt(who, size = 13.sp, color = colors.faint, lines = 1)
                }
                val isOpen = open == skill.name
                Txt(skill.about, Modifier.padding(horizontal = 14.dp), size = 13.5.sp, color = colors.muted, lines = if (isOpen) 8 else 2)
                if (isOpen) store.agents.filter { it.id in store.kit?.canSkills.orEmpty() }.forEach { agent ->
                    val has = agent.id in skill.agents
                    Option(agent.name, icon = "agent-${agent.id}", chosen = has) {
                        // It has to lie with one of them.
                        if (has && skill.agents.size == 1) store.toast = "${agent.name} is the only one that has it"
                        else {
                            val agents = if (has) skill.agents - agent.id else skill.agents + agent.id
                            store.request("skill_set", "name" to JsonPrimitive(skill.name), "agents" to JsonArray(agents.map(::JsonPrimitive)))
                        }
                    }
                }
            }
        }
    }
}
