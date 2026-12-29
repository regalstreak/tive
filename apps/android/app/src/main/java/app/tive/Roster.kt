package app.tive

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/** A chat, and the computer it is on if that is not the one looked at. */
private class Agented(val session: Session, val computer: OtherComputer?)

/** What is longer is read in the chat before it is answered. */
private const val SHORT = 600

/** All agents at once, of every project and computer: who needs the user, who works, who is done. */
@Composable
fun RosterPage(store: Store, nav: Navigator, onBack: () -> Unit, onOpened: () -> Unit) = Column(Modifier.fillMaxSize()) {
    PageHead("All agents", onBack)
    val groups by remember {
        derivedStateOf {
            val here = store.sessions.associateBy { it.sid }
            val there = store.others.map { computer -> computer to computer.sessions.associateBy { it.sid } }
            List(4) { at ->
                val all = store.roster.getOrNull(at).orEmpty().mapNotNull { here[it] }.map { Agented(it, null) } +
                    there.flatMap { (computer, rows) -> computer.roster?.getOrNull(at).orEmpty().mapNotNull { rows[it] }.map { Agented(it, computer) } }
                // As the core sorts those of one computer.
                when (at) {
                    0 -> all.sortedBy { it.session.mtime }
                    1 -> all.sortedByDescending { it.session.since }
                    else -> all.sortedByDescending { it.session.mtime }
                }
            }
        }
    }
    if (groups.all { it.isEmpty() }) {
        if (!store.connected) return@Column Offline(store, Modifier.weight(1f))
        Box(Modifier.weight(1f).fillMaxWidth().padding(36.dp), Alignment.Center) {
            Txt("Nothing going on. What agents do in any project shows up here.", color = colors.muted, align = androidx.compose.ui.text.style.TextAlign.Center)
        }
        return@Column
    }
    val heads = listOf("Needs you" to colors.working, "Working" to colors.accent, "Done" to colors.added, "Later" to colors.faint)
    LazyColumn(
        Modifier.weight(1f).readable().align(Alignment.CenterHorizontally),
        contentPadding = PaddingValues(start = 16.dp, end = 16.dp, bottom = 40.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        groups.forEachIndexed { at, rows ->
            if (rows.isEmpty()) return@forEachIndexed
            item("head $at") {
                Row(Modifier.padding(start = 4.dp, top = 14.dp, bottom = 2.dp).semantics { heading() }, Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
                    Dot(heads[at].second)
                    Txt(heads[at].first, size = 15.sp, weight = FontWeight.Medium)
                    Txt("${rows.size}", size = 14.sp, color = colors.faint)
                }
            }
            items(rows, { "${it.computer?.id} ${it.session.sid}" }) { row ->
                Box(Modifier.animateItem(placementSpec = glide(), fadeInSpec = glide(), fadeOutSpec = glide())) {
                    AgentCard(store, nav, row, at) { store.open(row.session.sid, row.computer?.id); onOpened() }
                }
            }
        }
    }
}

@Composable
private fun AgentCard(store: Store, nav: Navigator, row: Agented, at: Int, onTap: () -> Unit) = Card(Modifier.fillMaxWidth()) {
    val session = row.session
    val dialog = session.dialog?.takeIf { session.blocked }
    val hold = if (row.computer == null) ({ nav.sheet = Sheet.Chat(session) }) else ({})
    Column(Modifier.fillMaxWidth().press(RoundedCornerShape(20.dp), onHold = hold, onTap = onTap).padding(horizontal = 14.dp, vertical = 12.dp), Arrangement.spacedBy(5.dp)) {
        Row(horizontalArrangement = Arrangement.spacedBy(9.dp), verticalAlignment = Alignment.CenterVertically) {
            Icon("agent-${session.agent}", size = 16.dp, color = colors.soft)
            Txt(session.title, Modifier.weight(1f), size = 15.5.sp, weight = FontWeight.Medium, lines = 1)
            if (at == 1) Working(dot = 4.dp)
        }
        // Whoever started it says best what it is for.
        val by = store.sessions.firstOrNull { row.computer == null && it.sid == session.by }
        val place = listOfNotNull(if (by != null) "for “${by.title}”" else projectName(session.folder), row.computer?.name).joinToString(" · ")
        val asked = dialog?.message.orEmpty().ifEmpty { dialog?.title.orEmpty() }
        val isCommand = dialog != null && dialog.message.isNotEmpty() && dialog.title.startsWith("Run this")
        val isLong = asked.length > SHORT || asked.lines().size > 12
        val says = when {
            at == 0 && asked.isNotEmpty() -> asked
            at < 2 -> doing(session)
            else -> session.outcome
        }
        if (dialog != null && dialog.message.isNotEmpty()) Txt(dialog.title, size = 14.sp, color = colors.soft)
        if (says.isNotEmpty()) Txt(
            says, size = if (isCommand) 13.sp else 14.sp, color = colors.muted, lines = if (at == 0 && !isLong) 14 else 3,
            family = if (isCommand) Mono else FontFamily.Default,
        )
        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
            Txt(place, Modifier.weight(1f), size = 12.5.sp, color = colors.faint, lines = 1)
            session.changes?.let { Counts(it.additions, it.deletions) }
            Txt(session.later?.let(::comesBack) ?: ago(if (session.busy && session.since > 0) session.since.toDouble() else session.mtime), size = 12.5.sp, color = colors.faint)
        }
        val options = dialog?.options.orEmpty()
        if (dialog != null && dialog.method != "secret" && options.isNotEmpty()) {
            if (isLong) Pill("Read it and answer", Modifier.padding(top = 4.dp), height = 38.dp, onTap = onTap)
            else FlowRow(Modifier.padding(top = 4.dp), Arrangement.spacedBy(8.dp), Arrangement.spacedBy(8.dp)) {
                // Another question may have come in under the finger.
                val ready = settled(dialog.id)
                options.forEachIndexed { ix, option -> Pill(option, primary = ix == 0, enabled = ready, height = 38.dp) { store.answer(session, row.computer?.id, option) } }
            }
        } else if (dialog != null) Pill("Answer", Modifier.padding(top = 4.dp), height = 38.dp, onTap = onTap)
    }
}
