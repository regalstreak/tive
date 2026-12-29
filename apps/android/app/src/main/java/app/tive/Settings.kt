package app.tive

import kotlinx.serialization.json.JsonPrimitive
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

@Composable
fun Heading(text: String) {
    val edge = Modifier.padding(start = 6.dp, top = 24.dp, bottom = 9.dp).semantics { heading() }
    Txt(text, edge, size = 14.sp, color = colors.muted, weight = FontWeight.Medium)
}

@Composable
private fun Line(
    title: String, detail: String = "", icon: String? = null, dim: Boolean = false, onTap: (() -> Unit)? = null,
    end: @Composable () -> Unit = {},
) = Row(
    Modifier.fillMaxWidth().then(if (onTap != null) Modifier.press(RoundedCornerShape(0.dp), onTap = onTap) else Modifier)
        .heightIn(min = 60.dp).padding(horizontal = 16.dp, vertical = 10.dp),
    Arrangement.spacedBy(13.dp), Alignment.CenterVertically,
) {
    if (icon != null) {
        Box(Modifier.size(36.dp).lit(Lit.Button, RoundedCornerShape(11.dp)), Alignment.Center) {
            Icon(icon, size = 19.dp, color = if (dim) colors.muted else colors.text)
        }
    }
    Column(Modifier.weight(1f)) {
        Txt(title, size = 16.sp, color = if (dim) colors.soft else colors.text)
        if (detail.isNotEmpty()) Txt(detail, size = 13.5.sp, color = colors.muted)
    }
    end()
}

val INSET = 65.dp

@Composable
fun SettingsPage(store: Store, nav: Navigator, askToNotify: () -> Unit, onBack: () -> Unit) = Column(Modifier.fillMaxSize()) {
    PageHead("Settings", onBack)
    Column(Modifier.readable().align(Alignment.CenterHorizontally).verticalScroll(rememberScrollState()).padding(horizontal = 16.dp).navigationBarsPadding().padding(bottom = 24.dp)) {
        Computers(store, nav)

        Heading("New chats start with")
        Card(Modifier.fillMaxWidth()) {
            Column {
                var chosen by remember { mutableStateOf(store.prefs.agent) }
                store.agents.forEachIndexed { ix, agent ->
                    if (ix > 0) Rule(INSET)
                    val ready = agent.problem == null
                    val pick = { chosen = agent.id; store.prefs.agent = agent.id }
                    val update = store.updates.firstOrNull { it.agent == agent.id }?.says
                    val detail = update ?: if (ready) "${agent.models.size} models" else "Not ready on your computer"
                    Line(agent.name, detail, "agent-${agent.id}", !ready, pick.takeIf { ready }) {
                        if (chosen == agent.id) Icon("check", size = 20.dp, color = colors.accent)
                        if (agent.added) RoundButton("trash", "Remove ${agent.name}", glyph = 17.dp, color = colors.faint) {
                            store.questions += Question("Remove ${agent.name}?", "Its chats stay.", "Remove", kind = Question.Kind.Link) {
                                store.request("agent_remove", "agent" to JsonPrimitive(agent.id))
                            }
                        }
                        if (!ready) Pill("Check again", height = 36.dp) {
                            store.request("models", "refresh" to JsonPrimitive(true))
                            store.toast = "Asking your agents again…"
                        }
                    }
                }
                if (store.agents.isNotEmpty()) {
                    Rule(INSET)
                    val busy = store.updates.any { it.state == "running" }
                    val update = { store.request("agents_update") }
                    Line("Add an agent", "Any that speaks ACP, from the list or by its command", "plus", onTap = { nav.sheet = Sheet.NewAgent })
                    Rule(INSET)
                    Line(if (busy) "Updating…" else "Update all agents", "Each on your computer, by its own command", "download", onTap = update.takeIf { !busy })
                } else Line("Not connected", "Your agents show up here once it is")
            }
        }

        KitSettings(store, nav)

        Heading("Notices, on all your devices")
        Card(Modifier.fillMaxWidth()) {
            Column {
                fun set(key: String, value: kotlinx.serialization.json.JsonElement) = store.request("settings_set", key to value)
                Where("When an agent needs me", store.needsOn) { set("needsOn", JsonPrimitive(it)) }
                Rule(16.dp)
                Where("When an agent is done", store.doneOn) { set("doneOn", JsonPrimitive(it)) }
                Rule(16.dp)
                Line("Only the device I am at", "Phones hear of it three minutes later, if you have not looked by then") {
                    Toggle(store.oneDevice, "Only the device I am at") { set("oneDevice", JsonPrimitive(!store.oneDevice)) }
                }
                Rule(16.dp)
                val hours = store.quiet ?: listOf(22 * 60, 7 * 60)
                fun clock(at: Int) = "%d:%02d".format(at / 60, at % 60)
                Line("Quiet hours", "Nothing is told from ${clock(hours[0])} to ${clock(hours[1])}") {
                    Toggle(store.quiet != null, "Quiet hours") {
                        val now = if (store.quiet != null) kotlinx.serialization.json.JsonNull else kotlinx.serialization.json.JsonArray(hours.map(::JsonPrimitive))
                        set("quiet", now)
                    }
                }
            }
        }

        Heading("Dictation")
        Card(Modifier.fillMaxWidth()) {
            LaunchedEffect(store.connected) { if (store.connected) store.request("speech") }
            val speech = store.speech
            val model = speech?.models?.firstOrNull { it.id == (store.prefs.ownModel ?: speech.model) }
            val (name, detail) = when {
                store.prefs.ownDictation -> "This phone's own" to "One language at a time, the one of your phone"
                model != null -> model.name to "${model.place}, for ${if (store.prefs.ownModel != null) "this phone" else "all your devices"}"
                else -> "Not chosen yet" to "What turns your words into text"
            }
            Line(name, detail, "mic", onTap = { nav.sheet = Sheet.Dictation }) { Icon("right", size = 15.dp, color = colors.faint) }
        }

        if (store.plugins.isNotEmpty()) {
            Heading("Blocks of your own")
            PluginSettings(store)
        }

        Heading("This phone")
        Card(Modifier.fillMaxWidth()) {
            Column {
                val what = "Tell me when an agent is done"
                Line(what, if (Push.isPossible) "Also when it needs you, even with Tive closed" else "Stays connected in the background, which keeps a small notification there") {
                    Toggle(store.prefs.stay, what) {
                        store.prefs.stay = it
                        store.registerPush()
                        if (it) askToNotify()
                    }
                }
                Rule(16.dp)
                Line("Show what works", "One quiet line on the lock screen while an agent works, with a way to stop it. Stays connected for that long.") {
                    Toggle(store.prefs.progress, "Show what works") {
                        store.prefs.progress = it
                        if (it) askToNotify()
                    }
                }
                Rule(16.dp)
                val context = LocalContext.current
                Line("Lock Tive", "Asks for your fingerprint, face or code. Whoever opens Tive can use your computer. Notifications then leave out what was said.") {
                    Toggle(store.prefs.lock, "Lock Tive") { on ->
                        when {
                            on && !canLock(context) -> store.toast = "Set a screen lock on your phone first"
                            // Off only for who could open it.
                            else -> askWhoItIs(context) {
                                store.prefs.lock = on
                                // What is there already says too much.
                                if (on) store.notices.clearAll()
                            }
                        }
                    }
                }
                Rule(16.dp)
                Line("While an agent works", if (store.steers) "What you send steers it, after the step it is on. Hold Send for other ways." else "What you send waits until it is done. Hold Send for other ways.") {
                    Choices(listOf("Steer", "Wait"), if (store.steers) 0 else 1) {
                        store.steers = it == 0
                        store.request("settings_set", "steers" to JsonPrimitive(it == 0))
                    }
                }
                Rule(16.dp)
                Line("Vibration", "When an agent is done or asks, and for what you send, answer and swipe") {
                    Toggle(store.prefs.vibrates, "Vibration") {
                        store.prefs.vibrates = it
                        store.feel(Feel.Yes)
                    }
                }
                Rule(16.dp)
                val looks = listOf("system", "light", "dark")
                Line("Appearance") {
                    Choices(listOf("Auto", "Light", "Dark"), looks.indexOf(store.prefs.appearance).coerceAtLeast(0)) {
                        store.prefs.appearance = looks[it]
                    }
                }
            }
        }

        Heading("Keyboard")
        Card(Modifier.fillMaxWidth()) {
            Column {
                Line("Correct what I write", "Suggestions and corrections in the message box") { Toggle(store.prefs.corrects, "Correct what I write") { store.prefs.corrects = it } }
                Rule(16.dp)
                Line("Opens by itself", "With a new chat, and with a terminal") { Toggle(store.prefs.keyboardOpens, "Opens by itself") { store.prefs.keyboardOpens = it } }
                Rule(16.dp)
                Line("Stays after sending") { Toggle(store.prefs.keyboardStays, "Stays after sending") { store.prefs.keyboardStays = it } }
                Rule(16.dp)
                Line("Keys above it, in terminals", "Which there are, their order, and your own", onTap = { nav.sheet = Sheet.Keys }) { Icon("right", size = 15.dp, color = colors.faint) }
            }
        }

        Heading("Terminal")
        Card(Modifier.fillMaxWidth()) {
            Column {
                Line("Text and cursor", "Font, size, lines and the cursor, on this phone", onTap = { nav.sheet = Sheet.TerminalText }) { Icon("right", size = 15.dp, color = colors.faint) }
                Rule(16.dp)
                Line("Colours in the dark", store.lookDark?.name ?: "The usual colours", onTap = { nav.sheet = Sheet.Looks(true) }) { Icon("right", size = 15.dp, color = colors.faint) }
                Rule(16.dp)
                Line("Colours in the light", store.lookLight?.name ?: "The usual colours", onTap = { nav.sheet = Sheet.Looks(false) }) { Icon("right", size = 15.dp, color = colors.faint) }
                Rule(16.dp)
                Line("Programs may copy", "Lets what runs in a terminal change your clipboard. Otherwise Tive shows it and you decide.") {
                    Toggle(store.prefs.programsCopy, "Programs in the terminal may copy") { store.prefs.programsCopy = it }
                }
            }
        }
        val context = androidx.compose.ui.platform.LocalContext.current
        val number = remember { context.packageManager.getPackageInfo(context.packageName, 0).versionName }
        val version = "Tive $number. Connects straight to your computer when it can, and is always encrypted."
        val clipboard = androidx.compose.ui.platform.LocalClipboardManager.current
        LaunchedEffect(store.report) {
            val text = store.report ?: return@LaunchedEffect
            clipboard.setText(androidx.compose.ui.text.AnnotatedString(text))
            store.toast = "Copied. Read it before you send it to someone"
            store.report = null
        }
        Card(Modifier.fillMaxWidth().padding(top = 18.dp)) {
            Line("Something is wrong?", "Copy a report: no keys, and nothing from your chats", onTap = { store.request("report") })
        }
        Txt(version, Modifier.padding(horizontal = 6.dp, vertical = 18.dp), size = 13.sp, color = colors.faint)
    }
}

@Composable
private fun Computers(store: Store, nav: Navigator) {
    var leaving by remember { mutableStateOf<String?>(null) }
    Heading("Computers")
    Card(Modifier.fillMaxWidth()) {
        Column {
            store.computers.forEach { computer ->
                val current = computer.id == store.current
                val asks = leaving == computer.id
                val detail = when {
                    asks -> "Tap again to forget it"
                    !current -> "Tap to switch"
                    store.refused != null -> store.refused!!
                    store.connected -> "Connected"
                    else -> "Connecting…"
                }
                val pick = { store.select(computer.id) }
                Line(computer.name, detail, "laptop", !current, pick.takeIf { !current }) {
                    if (current) Dot(if (store.connected) colors.added else colors.working)
                    val color = if (asks) colors.removed else colors.faint
                    RoundButton("trash", "Forget ${computer.name}", glyph = 17.dp, color = color) {
                        if (asks) store.forget(computer.id) else leaving = computer.id
                    }
                }
                Rule(INSET)
            }
            Line("Connect another computer", icon = "plus", onTap = { nav.place = Place.Pair })
        }
    }
}

/** Which devices tell of something. */
@Composable
private fun Where(title: String, on: String, choose: (String) -> Unit) = Column(Modifier.padding(horizontal = 16.dp, vertical = 12.dp), Arrangement.spacedBy(9.dp)) {
    val places = listOf("all" to "All", "computers" to "Computers", "phones" to "Phones", "none" to "None")
    Txt(title, size = 16.sp)
    Choices(places.map { it.second }, places.indexOfFirst { it.first == on }.coerceAtLeast(0)) { choose(places[it].first) }
}
