package app.tive

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.serialization.json.JsonPrimitive

/** What was put aside, to have it back, and what was committed. */
@Composable
fun ColumnScope.PastPage(store: Store) {
    LaunchedEffect(store.open) { store.askPast() }
    val past = store.past
    if (past == null || past.commits.isEmpty() && past.stashes.isEmpty()) {
        Box(Modifier.weight(1f).fillMaxWidth().navigationBarsPadding(), Alignment.Center) {
            if (past == null) Working() else Txt("Nothing was committed yet", color = colors.muted)
        }
        return
    }
    LazyColumn(Modifier.weight(1f), contentPadding = PaddingValues(start = 20.dp, end = 12.dp, bottom = 30.dp)) {
        items(past.stashes.size, { past.stashes[it].id }) { at ->
            val one = past.stashes[at]
            Line(one.title.ifEmpty { "Changes on ${one.branch}" }, "Put aside · ${ago(one.at)}") {
                Pill("Bring back", enabled = !store.gitBusy, height = 34.dp) { store.git("bring_out", "commit" to JsonPrimitive(one.id)) }
            }
        }
        items(past.commits.size, { past.commits[it].id }) { at ->
            val one = past.commits[at]
            val waits = if (one.pushed == false) " · not pushed" else ""
            val day = dayOf(one.at)
            if (past.commits.getOrNull(at - 1)?.let { dayOf(it.at) } != day) {
                Txt(day, Modifier.padding(top = if (at == 0) 4.dp else 18.dp, bottom = 4.dp), size = 13.sp, weight = FontWeight.Medium, color = colors.muted)
            }
            Line(one.title, "${one.by} · ${one.short}$waits", { Face(one.by, store.faces[one.email]) }) {
                Txt(TIME.format(java.util.Date(one.at.toLong())), size = 12.5.sp, color = colors.faint)
            }
        }
        if (past.more) item("more") { Pill("Earlier ones", Modifier.padding(top = 8.dp), height = 34.dp) { store.askPast(past.commits.size) } }
    }
}

@Composable
private fun Line(title: String, about: String, start: @Composable () -> Unit = {}, end: @Composable () -> Unit) =
    Row(Modifier.fillMaxWidth().padding(vertical = 8.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
        start()
        Column(Modifier.weight(1f)) {
            Txt(title, size = 15.sp, lines = 2)
            Txt(about, size = 12.5.sp, color = colors.faint, lines = 1)
        }
        end()
    }

private val TIME = java.text.SimpleDateFormat("HH:mm", java.util.Locale.ENGLISH)

/** "Today", "Yesterday", "Monday, 28 December", with the year if it is another one. */
private fun dayOf(at: Double): String {
    val zone = java.time.ZoneId.systemDefault()
    val day = java.time.Instant.ofEpochMilli(at.toLong()).atZone(zone).toLocalDate()
    val today = java.time.LocalDate.now(zone)
    val pattern = if (day.year == today.year) "EEEE, d MMMM" else "d MMMM yyyy"
    return when (day) {
        today -> "Today"
        today.minusDays(1) -> "Yesterday"
        else -> day.format(java.time.format.DateTimeFormatter.ofPattern(pattern, java.util.Locale.ENGLISH))
    }
}

/** Whoever it was: a picture, or two letters in a colour of their own until there is one. */
@Composable
private fun Face(name: String, picture: ImageBitmap?) {
    val ink = tileInk(name.sumOf { it.code } % 10)
    Box(Modifier.size(34.dp).clip(CircleShape).background(ink.copy(alpha = 0.16f)), Alignment.Center) {
        Txt(initials(name), size = 13.sp, weight = FontWeight.SemiBold, color = ink)
        AnimatedVisibility(picture != null, enter = fadeIn()) {
            picture?.let { Image(it, name, Modifier.fillMaxSize()) }
        }
    }
}

/** A merge or the like that waits for decisions, and the ways out of it. */
@Composable
fun Unfinished(store: Store, standing: Standing) {
    var sure by remember { mutableStateOf(false) }
    val count = standing.conflicts
    val says = when (count) {
        0 -> "This ${standing.unfinished} can go on"
        1 -> "1 file does not fit together"
        else -> "$count files do not fit together"
    }
    Column(
        Modifier.fillMaxWidth().navigationBarsPadding().padding(horizontal = 12.dp, vertical = 8.dp)
            .lit(Lit.Card, RoundedCornerShape(20.dp)).padding(12.dp),
        Arrangement.spacedBy(10.dp),
    ) {
        Txt(says, size = 14.5.sp, weight = FontWeight.Medium)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            if (count > 0) Pill("Ask the agent", primary = true, height = 36.dp) { store.conflictTask() }
            else if (standing.unfinished != null) Pill("Go on", primary = true, enabled = !store.gitBusy, height = 36.dp) { store.git("git_finish") }
            if (standing.unfinished != null) Pill(if (sure) "Tap again" else "Give up", enabled = !store.gitBusy, height = 36.dp) {
                if (sure) store.git("git_finish", "gives_up" to JsonPrimitive(true))
                sure = !sure
            }
        }
    }
}
