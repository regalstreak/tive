package app.tive

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay
import kotlinx.serialization.json.JsonPrimitive

/** The pull request of the branch: how it stands, its checks, what was said about it, and merging it. */
@Composable
fun PullPage(store: Store) {
    val pull = store.pull
    LaunchedEffect(store.open) { store.askPull() }
    // While checks run, it is asked again.
    LaunchedEffect(pull) {
        if ((pull?.running ?: 0) == 0) return@LaunchedEffect
        delay(20_000)
        store.askPull()
    }
    if (pull == null) return NoPull(store)
    val context = LocalContext.current
    val agent = store.agents.firstOrNull { it.id == store.meta.agent }?.name ?: "the agent"
    fun visit(url: String?) = url?.let(::webLink)?.let { openLink(context, it) }
    Column(Modifier.fillMaxSize()) {
        Column(
            Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(horizontal = 18.dp).padding(top = 10.dp, bottom = 18.dp),
            Arrangement.spacedBy(22.dp),
        ) {
            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    Txt(pull.title, Modifier.weight(1f), size = 18.sp, weight = FontWeight.SemiBold)
                    RoundButton("open", "Open it on GitHub", size = 36.dp, glyph = 17.dp) { visit(pull.url) }
                }
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                    val (word, color) = when (pull.state) {
                        "merged" -> "Merged" to colors.accent
                        "closed" -> "Closed" to colors.removed
                        "draft" -> "Draft" to colors.muted
                        else -> "Open" to colors.added
                    }
                    Dot(color)
                    Txt("$word · #${pull.number}", size = 14.sp, color = colors.soft)
                    Counts(pull.additions, pull.deletions)
                }
                Txt("${pull.head} into ${pull.base}", size = 14.sp, color = colors.muted, lines = 1)
            }
            if (pull.isOpen) {
                val watches = store.meta.watchesPull
                Row(
                    Modifier.fillMaxWidth().lit(Lit.Card, RoundedCornerShape(16.dp)).padding(14.dp),
                    Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
                ) {
                    Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
                        Txt("Keep an eye on it", size = 16.sp, weight = FontWeight.Medium)
                        Txt("$agent fixes checks that fail, looks at what your team says, and resolves conflicts", size = 13.5.sp, color = colors.muted)
                    }
                    Toggle(watches, "Keep an eye on it") {
                        store.request("pull_watch", "sid" to JsonPrimitive(store.open.orEmpty()), "on" to JsonPrimitive(!watches))
                    }
                }
            }
            if (pull.checks.isNotEmpty()) {
                Column {
                    Title("Checks", pull.checksSay)
                    pull.checks.forEach { check ->
                        Row(
                            Modifier.fillMaxWidth().tap(enabled = check.url != null, shrink = 0.985f) { visit(check.url) }.heightIn(min = 40.dp),
                            Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
                        ) {
                            Box(Modifier.width(22.dp), Alignment.Center) {
                                when (check.state) {
                                    "failed" -> Icon("close", size = 15.dp, color = colors.removed)
                                    "running" -> Working(dot = 3.5.dp)
                                    "passed" -> Icon("check", size = 15.dp, color = colors.added)
                                    else -> Icon("minimize", size = 15.dp, color = colors.faint)
                                }
                            }
                            Txt(check.name, Modifier.weight(1f), color = if (check.state == "failed") colors.text else colors.soft, lines = 1)
                            check.of?.let { Txt(it, size = 13.sp, color = colors.faint, lines = 1) }
                        }
                    }
                    if (pull.isOpen && pull.failed > 0) {
                        Pill("Let $agent fix it", Modifier.fillMaxWidth().padding(top = 10.dp), primary = true) { store.pullTask("checks") }
                    }
                }
            }
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Title("Review", pull.reviewSays)
                if (pull.earlier > 0) Txt("${pull.earlier} earlier comments are on GitHub", size = 13.sp, color = colors.faint)
                pull.comments.forEach { said ->
                    Column(
                        Modifier.fillMaxWidth().tap(enabled = said.url != null, shrink = 0.985f) { visit(said.url) }
                            .lit(Lit.Card, RoundedCornerShape(16.dp)).padding(14.dp),
                        Arrangement.spacedBy(4.dp),
                    ) {
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                            Txt(said.by.orEmpty(), Modifier.weight(1f), weight = FontWeight.Medium, lines = 1)
                            said.at?.let { Txt(ago(it), size = 13.sp, color = colors.faint) }
                        }
                        said.path?.let { Txt(if (said.line == null) it else "$it:${said.line}", size = 12.5.sp, color = colors.muted, lines = 1, family = Mono) }
                        Txt(said.text.lineSequence().filter { it.isNotBlank() }.take(6).joinToString("\n"), size = 14.5.sp, color = colors.soft)
                    }
                }
                if (pull.isOpen && pull.comments.isNotEmpty()) {
                    Pill("Let $agent go through them", Modifier.fillMaxWidth()) { store.pullTask("comments") }
                }
            }
        }
        if (pull.isOpen) Merge(store, pull, agent)
    }
}

@Composable
private fun Title(name: String, says: String) = Row(Modifier.fillMaxWidth().padding(bottom = 4.dp), verticalAlignment = Alignment.CenterVertically) {
    Txt(name, Modifier.weight(1f), size = 16.sp, weight = FontWeight.Medium)
    Txt(says, size = 13.5.sp, color = colors.muted, lines = 1)
}

@Composable
private fun Merge(store: Store, pull: PullRequest, agent: String) = Column(
    Modifier.fillMaxWidth().padding(horizontal = 18.dp, vertical = 10.dp).navigationBarsPadding(), Arrangement.spacedBy(8.dp),
) {
    var sure by remember(pull.number) { mutableStateOf(false) }
    pull.blocks?.let { Txt(it, Modifier.fillMaxWidth(), size = 13.5.sp, color = colors.muted, align = TextAlign.Center) }
    if (pull.conflicts) Pill("Let $agent resolve it", Modifier.fillMaxWidth()) { store.pullTask("conflicts") }
    val label = if (store.gitBusy) "Merging…" else if (sure) "Tap again to merge into ${pull.base}" else "Merge into ${pull.base}"
    Pill(label, Modifier.fillMaxWidth(), primary = true, enabled = pull.blocks == null && !store.gitBusy) {
        if (sure) store.git("pull_merge", "number" to JsonPrimitive(pull.number))
        sure = !sure
    }
}

@Composable
private fun NoPull(store: Store) = Column(
    Modifier.fillMaxSize().padding(32.dp), Arrangement.spacedBy(6.dp, Alignment.CenterVertically), Alignment.CenterHorizontally,
) {
    if (!store.pullAsked) return@Column Working()
    val problem = store.pullProblem
    val standing = store.standing
    val onMain = standing?.branch == standing?.defaultBranch
    Txt(if (problem != null) "Cannot ask GitHub" else if (onMain) "No pull request" else "No pull request yet", size = 17.sp, weight = FontWeight.Medium)
    val detail = problem ?: if (onMain) "One is made from a branch. Commit to a new one to start it" else "Commit and push this branch, and create one there"
    Txt(detail, color = colors.muted, align = TextAlign.Center)
    if (problem != null) Pill("Try again", Modifier.padding(top = 8.dp), height = 38.dp) { store.pullAsked = false; store.askPull() }
}
