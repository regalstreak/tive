package app.tive

import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay

/** Something from outside wants what only the user can allow. Anything but `yes` is a no. */
class Question(
    val title: String,
    val detail: String,
    val yes: String,
    val no: String = "Cancel",
    /** What there is to know: what it is, and whether it is an address or a key. */
    val facts: List<Triple<String, String, Boolean>> = emptyList(),
    val kind: Kind,
    val onNo: () -> Unit = {},
    val onYes: () -> Unit,
) {
    enum class Kind { Pair, Reach, Save, Link }
}

/** True once what is shown was there long enough to be meant by a tap. */
@Composable
fun settled(what: Any?): Boolean {
    var ready by remember(what) { mutableStateOf(false) }
    LaunchedEffect(what) {
        delay(700)
        ready = true
    }
    return ready
}

/** Over everything, one after the other. Not there while the app is locked. */
@Composable
fun Questions(store: Store) {
    val first = store.questions.firstOrNull()
    SheetHost(first, { first?.let { store.answer(it, false) } }) { question ->
        val ready = settled(question)
        Column(
            Modifier.verticalScroll(rememberScrollState()).padding(start = 22.dp, end = 22.dp, top = 6.dp, bottom = 16.dp),
            Arrangement.spacedBy(14.dp),
        ) {
            Txt(question.title, size = 18.sp, weight = FontWeight.SemiBold)
            if (question.facts.isNotEmpty()) {
                Card(Modifier.fillMaxWidth()) {
                    question.facts.forEachIndexed { ix, (name, value, exact) ->
                        if (ix > 0) Rule(16.dp)
                        Column(Modifier.padding(horizontal = 16.dp, vertical = 11.dp)) {
                            Txt(name, size = 13.5.sp, color = colors.muted)
                            Txt(value, size = if (exact) 15.sp else 16.sp, family = if (exact) Mono else androidx.compose.ui.text.font.FontFamily.Default)
                        }
                    }
                }
            }
            if (question.detail.isNotEmpty()) Txt(question.detail, color = colors.muted)
            Row(Modifier.padding(top = 4.dp), Arrangement.spacedBy(10.dp)) {
                Pill(question.no, Modifier.weight(1f)) { store.answer(question, false) }
                Pill(question.yes, Modifier.weight(1f), primary = true, enabled = ready) { store.answer(question, true) }
            }
        }
    }
}

/** Says why not, or asks whether to connect to the computer of a link. */
fun Store.askToPair(link: String, onDone: () -> Unit = {}): String? {
    val read = readLink(link) ?: return "That is not a code of Tive"
    val name = plain(read.name, 60).ifEmpty { "Computer" }
    val now = computers.firstOrNull { it.id == current }?.name
    val facts = listOfNotNull(
        Triple("It calls itself", name, false),
        Triple("Its key starts with", read.key, true),
        read.known?.let { Triple("This phone knows it as", plain(it, 60), false) },
    )
    val warning = "What you write in Tive, with your files and pictures, goes to it. " +
        "Connect only if you just made this code yourself, on a computer of yours."
    val leaves = if (now != null && read.known == null) " This phone then leaves ${plain(now, 60)}, which stays in the settings." else ""
    // A newer code takes the place of one that nobody answered.
    questions.removeAll { it.kind == Question.Kind.Pair }
    questions += Question("Connect to this computer?", warning + leaves, "Connect", facts = facts, kind = Question.Kind.Pair) {
        val problem = pair(link)
        if (problem == null) onDone() else toast = problem
    }
    return null
}

/** A page of the browser wants to get at the computer. */
fun Store.askToReach(id: Long, site: String, port: Int) {
    val detail = "Whatever answers at that port will do what the website asks, and the website can read the answers. " +
        "Your choice counts until you leave the browser."
    val title = "${siteName(site)} wants to reach localhost:$port on your computer"
    questions += Question(title, detail, "Allow", "Don’t allow", kind = Question.Kind.Reach, onNo = { reach(id, false) }) { reach(id, true) }
}

/** Opens a link in the browser of the phone, but not without a word if it does not say where it leads. */
fun Store.follow(context: Context, link: String, text: String) {
    val web = webLink(link)
    if (web == null) {
        toast = "Tive opens only links to websites"
        return
    }
    if (saysWhere(text, web)) return openLink(context, web)
    val facts = listOf(Triple("Leads to", plain(web.address, 600), true))
    questions.removeAll { it.kind == Question.Kind.Link }
    questions += Question("Open ${web.host}?", "", "Open", facts = facts, kind = Question.Kind.Link) { openLink(context, web) }
}

fun openLink(context: Context, link: WebLink) {
    // Browsers know schemes in small letters only.
    val address = Uri.parse(link.address).normalizeScheme()
    runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, address).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }
}
