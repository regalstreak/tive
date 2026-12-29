package app.tive

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.format.DateTimeFormatter

private val PRESETS = listOf(
    "On a new issue" to "on issue",
    "Every 30 minutes" to "30m",
    "Hourly" to "1h",
    "Daily at 9" to "daily@09:00",
    "Weekdays at 9" to "weekdays@09:00",
    "Mondays at 9" to "mon@09:00",
)

private fun moment(at: Double): String {
    val then = Instant.ofEpochMilli(at.toLong()).atZone(ZoneId.systemDefault())
    val time = then.format(DateTimeFormatter.ofPattern("HH:mm"))
    val today = LocalDate.now()
    return when (then.toLocalDate()) {
        today -> "today at $time"
        today.plusDays(1) -> "tomorrow at $time"
        today.minusDays(1) -> "yesterday at $time"
        else -> then.format(DateTimeFormatter.ofPattern("EEE d MMM")) + " at $time"
    }
}

@Composable
fun SchedulesPage(store: Store, onBack: () -> Unit, onOpened: () -> Unit) {
    // The one being written; a blank one is new.
    var form by remember { mutableStateOf<Schedule?>(null) }
    BackHandler(form != null) { form = null }
    val editing = form
    if (editing != null) {
        Form(store, editing) { form = null }
        return
    }
    val new = { form = Schedule(cwd = store.meta.folder.ifEmpty { store.defaultCwd }) }
    Column(Modifier.fillMaxSize()) {
        PageHead("Schedules", onBack) {
            if (store.schedules.isNotEmpty()) RoundButton("plus", "New schedule", size = 44.dp, color = colors.text, onTap = new)
        }
        if (store.schedules.isEmpty() && !store.connected) {
            Offline(store, Modifier.weight(1f))
            return@Column
        }
        if (store.schedules.isEmpty()) {
            Column(Modifier.fillMaxSize().padding(36.dp), Arrangement.Center, Alignment.CenterHorizontally) {
                Box(Modifier.size(60.dp).lit(Lit.Button, RoundedCornerShape(19.dp)), Alignment.Center) {
                    Icon("clock", size = 27.dp, color = colors.soft)
                }
                Txt("Let an agent work on its own", Modifier.padding(top = 18.dp), size = 17.sp, weight = FontWeight.Medium)
                val example = "A summary of last night's changes every morning, or a check that runs every hour."
                Txt(example, Modifier.padding(top = 5.dp, bottom = 20.dp), color = colors.muted, align = TextAlign.Center)
                Pill("New schedule", primary = true, onTap = new)
            }
            return@Column
        }
        Column(
            Modifier.readable().align(Alignment.CenterHorizontally).verticalScroll(rememberScrollState()).padding(horizontal = 16.dp).navigationBarsPadding(),
            Arrangement.spacedBy(10.dp),
        ) { store.schedules.forEach { schedule -> Row(store, schedule, { form = schedule }, onOpened) } }
    }
}

@Composable
private fun Row(store: Store, schedule: Schedule, onEdit: () -> Unit, onOpened: () -> Unit) = Card(Modifier.fillMaxWidth()) {
    Column(Modifier.press(RoundedCornerShape(0.dp), onTap = onEdit).padding(start = 16.dp, end = 12.dp, top = 13.dp, bottom = 6.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Txt(schedule.name, size = 16.sp, weight = FontWeight.Medium, lines = 1, color = if (schedule.enabled) colors.text else colors.muted)
                val next = schedule.nextRunAt?.takeIf { schedule.enabled }?.let { "next ${moment(it)}" }
                Txt(listOfNotNull(schedule.cadenceLabel, next).joinToString(" · "), size = 13.5.sp, color = colors.muted)
            }
            Toggle(schedule.enabled, schedule.name) { save(store, schedule.copy(enabled = it), schedule.cron) }
        }
        Row(Modifier.offset(x = (-8).dp), verticalAlignment = Alignment.CenterVertically) {
            val id = JsonPrimitive(schedule.id)
            Txt("Run now", Modifier.tap { store.request("run_schedule", "scheduleId" to id) }.padding(8.dp), size = 14.sp, color = colors.accent)
            val last = schedule.lastRunAt
            val sid = schedule.lastSid
            if (last != null && sid != null) {
                val failed = schedule.lastStatus != null && schedule.lastStatus != "ok"
                val text = "${if (failed) "Failed" else "Ran"} ${moment(last)}"
                val open = Modifier.tap { store.open(sid); onOpened() }.padding(8.dp)
                Txt(text, open, size = 14.sp, color = if (failed) colors.removed else colors.muted, lines = 1)
            }
        }
    }
}

private fun save(store: Store, schedule: Schedule, cadence: String) {
    val fields = buildJsonObject {
        if (schedule.id.isNotEmpty()) put("id", JsonPrimitive(schedule.id))
        put("name", JsonPrimitive(schedule.name))
        put("prompt", JsonPrimitive(schedule.prompt))
        put("cadence", JsonPrimitive(cadence))
        schedule.cwd?.let { put("cwd", JsonPrimitive(it)) }
        put("enabled", JsonPrimitive(schedule.enabled))
    }
    store.request("save_schedule", "schedule" to fields)
}

@Composable
private fun Form(store: Store, schedule: Schedule, onDone: () -> Unit) = Column(Modifier.fillMaxSize().imePadding()) {
    var name by remember { mutableStateOf(schedule.name) }
    var prompt by remember { mutableStateOf(schedule.prompt) }
    var time by remember { mutableStateOf(schedule.cron) }
    var cwd by remember { mutableStateOf(schedule.cwd ?: store.defaultCwd) }
    var sure by remember { mutableStateOf(false) }
    PageHead(if (schedule.id.isEmpty()) "New schedule" else "Schedule", onDone) {
        val ready = name.isNotBlank() && prompt.isNotBlank() && time.isNotBlank()
        Pill("Save", primary = true, enabled = ready, height = 38.dp) {
            save(store, schedule.copy(name = name.trim(), prompt = prompt.trim(), cwd = cwd), time.trim())
            onDone()
        }
    }
    val page = Modifier.verticalScroll(rememberScrollState()).padding(horizontal = 16.dp).navigationBarsPadding()
    Column(page, Arrangement.spacedBy(8.dp)) {
        Label("Name")
        Field(name, "Morning check") { name = it }
        Label("What should the agent do?")
        Field(prompt, "Every run starts a new chat with this", single = false, lines = 3) { prompt = it }
        Label("When")
        Chips(PRESETS.map { it.first }, PRESETS.indexOfFirst { it.second == time }) { time = PRESETS[it].second }
        Field(
            time, "daily@09:00, 2h, or cron",
            keys = KeyboardOptions(
                autoCorrectEnabled = false, capitalization = KeyboardCapitalization.None, keyboardType = KeyboardType.Ascii,
            ),
        ) { time = it }
        Label("Where")
        val folders = (listOf(cwd) + store.sessions.map { it.folder }).distinct().filter { "/." !in it }.take(8)
        Chips(folders.map { projectName(it) }, folders.indexOf(cwd)) { cwd = folders[it] }
        if (schedule.id.isNotEmpty()) {
            Box(Modifier.padding(vertical = 18.dp)) {
                Pill(if (sure) "Tap again to delete" else "Delete") {
                    if (sure) {
                        store.request("delete_schedule", "scheduleId" to JsonPrimitive(schedule.id))
                        onDone()
                    }
                    sure = true
                }
            }
        }
    }
}

@Composable
private fun Label(text: String) =
    Txt(text, Modifier.padding(start = 4.dp, top = 12.dp), size = 14.sp, color = colors.muted, weight = FontWeight.Medium)

@Composable
private fun Chips(names: List<String>, chosen: Int, onChoose: (Int) -> Unit) =
    Row(Modifier.horizontalScroll(rememberScrollState()), Arrangement.spacedBy(7.dp)) {
        names.forEachIndexed { ix, name ->
            val on = ix == chosen
            Box(
                Modifier.tap { onChoose(ix) }.heightIn(min = 48.dp).padding(vertical = 5.dp).heightIn(min = 38.dp).then(if (on) Modifier.lit(colors.accent, CircleShape) else Modifier.lit(Lit.Quiet, CircleShape))
                    .padding(horizontal = 14.dp),
                Alignment.Center,
            ) { Txt(name, size = 14.sp, color = if (on) Color.White else colors.soft) }
        }
    }
