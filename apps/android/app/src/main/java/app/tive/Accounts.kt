package app.tive

import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.serialization.json.JsonPrimitive

/** The agents that can have several, until the computer has said which. */
val ACCOUNTED = listOf("claude", "codex")

/** What is left for an account; the usual one has no id. */
private fun Store.left(agent: String, account: String?) =
    plans.firstOrNull { it.agent == if (account == null) agent else "$agent@$account" }?.left.orEmpty()

/** Which account this chat has, if there is a choice. */
@Composable
fun AccountLine(store: Store, nav: Navigator) {
    LaunchedEffect(store.connected) { if (store.connected) store.request("accounts") }
    val agent = store.meta.agent
    if (agent !in store.withAccounts.ifEmpty { ACCOUNTED }) return
    val now = store.accounts.firstOrNull { it.id == store.meta.account }
    Option(now?.name ?: "Usual account", store.left(agent, now?.id).ifEmpty { "Choose another, or add one" }, "user") { nav.sheet = Sheet.Accounts }
}

/** The accounts of the agent of this chat. A new one is signed in to in a terminal, by the agent's own command. */
@Composable
fun AccountsSheet(store: Store, nav: Navigator, close: () -> Unit) = Column(Modifier.padding(horizontal = 8.dp)) {
    LaunchedEffect(store.connected) { if (store.connected) store.request("accounts") }
    val agent = store.agents.firstOrNull { it.id == store.meta.agent }
    var adding by remember { mutableStateOf(false) }
    var name by remember { mutableStateOf("") }
    var removing by remember { mutableStateOf(false) }
    SheetTitle(if (removing) "Remove an account" else "Accounts of ${agent?.name ?: "this agent"}")
    if (store.meta.agent !in store.withAccounts.ifEmpty { ACCOUNTED }) {
        return@Column Txt("This agent has one account alone", Modifier.padding(14.dp), color = colors.muted)
    }
    val more = store.accounts.filter { it.agent == store.meta.agent }
    if (adding) {
        fun add() {
            store.command("account_add", "agent" to JsonPrimitive(store.meta.agent), "name" to JsonPrimitive(name.trim()))
            close()
            nav.show(Tool.Terminal)
        }
        Column(Modifier.padding(8.dp), Arrangement.spacedBy(12.dp)) {
            Field(name, "A short name, such as Work", onDone = { if (name.isNotBlank()) add() }) { name = it }
            Pill("Add it and sign in", Modifier.fillMaxWidth(), primary = true, enabled = name.isNotBlank()) { add() }
            Txt("The agent asks you to sign in, in a terminal", size = 13.sp, color = colors.faint)
        }
        return@Column
    }
    if (removing) {
        more.forEach { one ->
            Option(one.name, "Its sign-in goes; the chats stay", "trash") {
                store.request("account_remove", "account" to JsonPrimitive(one.id))
                close()
            }
        }
        return@Column
    }
    fun use(id: String?) {
        if (id != store.meta.account) {
            store.command("account_use", "account" to JsonPrimitive(id))
            store.toast = "This chat goes on with it, and so do new ones of this project"
        }
        close()
    }
    Option("Usual account", store.left(store.meta.agent, null), "user", store.meta.account == null) { use(null) }
    more.forEach { one -> Option(one.name, store.left(one.agent, one.id), "user", store.meta.account == one.id) { use(one.id) } }
    Option("Add an account", icon = "plus") { adding = true }
    more.firstOrNull { it.id == store.meta.account }?.let { now ->
        Option("Sign in to ${now.name} again", "In a terminal", "terminal") {
            store.command("account_login", "account" to JsonPrimitive(now.id))
            close()
            nav.show(Tool.Terminal)
        }
    }
    if (more.isNotEmpty()) Option("Remove an account…", icon = "trash") { removing = true }
}
