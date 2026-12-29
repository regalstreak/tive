package app.tive

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.snapping.rememberSnapFlingBehavior
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull

/** As many rows come at once. */
private const val PIECE = 100

/** Rows of a list, whether all of them were sent or only those in sight. */
private class Rows(val count: Int, private val sent: List<JsonElement>?, private val pieces: Map<Int, List<JsonElement>>?) {
    /** Two with the same name would end the app. */
    private val names = sent?.let { rows ->
        val seen = HashSet<String>()
        rows.mapIndexed { ix, row -> (row as? JsonObject)?.get("id")?.let(::said)?.takeIf { seen.add(it) } ?: "at $ix" }
    }

    operator fun get(ix: Int): JsonElement? = if (sent != null) sent.getOrNull(ix) else pieces?.get(ix / PIECE * PIECE)?.getOrNull(ix % PIECE)
    fun name(ix: Int): Any = names?.getOrNull(ix) ?: ix
}

@Composable
private fun rows(part: Part, key: String, list: LazyListState): Rows {
    val held = LocalHeld.current
    val sent = (part[key] as? JsonArray)
    val name = part.id.orEmpty()
    val count = sent?.size ?: part.number("count")?.toInt() ?: 0
    if (sent == null) {
        val near by remember(list) { derivedStateOf { list.firstVisibleItemIndex / 25 } }
        // Another version of them has to be asked for again.
        LaunchedEffect(near, part["version"], count, held.store.connected) {
            if (count > 0) held.store.want(held.view, name, near * 25, near * 25 + 60)
        }
    }
    val pieces = held.store.rows["${held.view}/$name"]
    return if (sent != null) remember(part) { Rows(count, sent, null) } else Rows(count, null, pieces)
}

/** What a tap on a row does: its own, or that of the list with its id. */
private fun Held.press(part: Part, row: Part?, ix: Int): (() -> Unit)? {
    val own = row?.get("do")
    val action = own ?: part["do"] ?: return null
    return {
        hideKeyboard()
        act(action, if (own != null) null else row?.get("id") ?: JsonPrimitive(ix))
    }
}

/** On a phone, a file of a list can also be taken along. */
private fun taken(item: Part): List<Part> {
    if (item["drag"] == null || item["file"] == null) return emptyList()
    val ways = listOf(Triple("save", "Save to this phone", "download"), Triple("share", "Share", "share"))
    return ways.map { (own, title, icon) -> Part(JsonObject(mapOf("own" to own, "title" to title, "icon" to icon).mapValues { JsonPrimitive(it.value) })) }
}

@Composable
private fun menuOf(item: Part): (() -> Unit)? {
    val held = LocalHeld.current
    val context = LocalContext.current
    val menu = item.parts("menu") + taken(item)
    if (menu.isEmpty()) return null
    return {
        held.menu(item.text("title"), menu) { pick ->
            val thing = Thing(item.text("drag"))
            when (pick.text("own")) {
                "save" -> held.store.saves.start(thing)
                "share" -> held.store.saves.hand(context, thing, true)
                else -> held.act(pick["do"])
            }
        }
    }
}

@Composable
fun Things(part: Part, at: String, modifier: Modifier) {
    val held = LocalHeld.current
    val list = held.list(at)
    val rows = rows(part, "items", list)
    val drop = part["drop"]
    Box(modifier) {
        if (rows.count == 0) Txt(
            part.some("empty") ?: "Nothing here", Modifier.fillMaxWidth().padding(horizontal = 24.dp, vertical = 34.dp), color = colors.faint, align = TextAlign.Center,
        )
        else if (!part.grow && part["items"] != null && rows.count <= 40) Column(Modifier.fillMaxWidth()) {
            for (ix in 0 until rows.count) key(rows.name(ix)) { Item(part, rows[ix], ix, Modifier) }
        }
        else LazyColumn(
            (if (part.grow) Modifier.fillMaxSize() else Modifier.fillMaxWidth().heightIn(max = 560.dp)).dismissKeyboardOnScroll(list), list,
            contentPadding = PaddingValues(bottom = if (part.grow) 72.dp else 0.dp),
        ) {
            items(rows.count, { rows.name(it) }) { ix -> Item(part, rows[ix], ix, if (part["items"] != null) Modifier.animateItem(glide(), glide(), glide()) else Modifier) }
        }
        if (drop != null) Send(Modifier.align(Alignment.BottomEnd)) { paths -> held.act(drop, JsonArray(paths.map(::JsonPrimitive))) }
    }
}

/** Files of this phone for whatever takes files that are dropped on it. */
@Composable
private fun Send(modifier: Modifier, onSent: (List<String>) -> Unit) {
    val store = LocalHeld.current.store
    val pick = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { if (it.isNotEmpty()) store.sendFiles(it, onSent) }
    Box(modifier.padding(6.dp).tap(label = "Send files of this phone here", shrink = 0.9f) { pick.launch(arrayOf("*/*")) }.size(52.dp).bead(), Alignment.Center) {
        Icon("arrow-up", size = 22.dp, color = Color.White)
    }
}

@Composable
private fun Item(part: Part, row: JsonElement?, ix: Int, modifier: Modifier) {
    val held = LocalHeld.current
    val item = remember(row) { (row as? JsonObject)?.let(::Part) }
    if (item == null) {
        // On its way.
        Box(modifier.height(52.dp).padding(horizontal = 10.dp), Alignment.CenterStart) {
            Box(Modifier.width((120 + 37 * (ix % 5)).dp).height(10.dp).clip(CircleShape).background(colors.hover))
        }
        return
    }
    val press = held.press(part, item, ix)
    val menu = menuOf(item)
    val isChosen = part["chosen"] != null && part["chosen"] == item["id"]
    val done = (item["done"] as? JsonPrimitive)?.booleanOrNull
    val shape = RoundedCornerShape(13.dp)
    val tint = tone(item.text("tone"))
    Row(
        modifier.fillMaxWidth().then(if (isChosen) Modifier.lit(Lit.Row, shape) else Modifier)
            .then(if (press != null || menu != null) Modifier.press(shape, menu) { press?.invoke() ?: menu?.invoke() } else Modifier)
            .heightIn(min = 50.dp).padding(start = (8 + 17 * (item.number("depth") ?: 0.0)).dp, end = 2.dp),
        Arrangement.spacedBy(11.dp), Alignment.CenterVertically,
    ) {
        if (done != null) Box(Modifier.tap(label = if (done) "Done" else "Not done", shrink = 0.8f) { held.act(item["onDone"], JsonPrimitive(!done)) }.size(34.dp, 44.dp), Alignment.Center) {
            Icon(if (done) "check-circle" else "circle", size = 21.dp, color = if (done) colors.accent else colors.faint)
        }
        (item["open"] as? JsonPrimitive)?.booleanOrNull?.let { open ->
            // It unfolds by itself, whatever pressing the row does.
            val turn = item["turn"]
            if (turn == null) Arrow(open, 13.dp)
            else Box(Modifier.tap(label = if (open) "Fold" else "Unfold", shrink = 0.8f) { held.act(turn) }.size(28.dp, 44.dp), Alignment.Center) { Arrow(open, 13.dp) }
        } ?: if (item["depth"] != null) Spacer(Modifier.width(13.dp)) else Unit
        val picture = item.some("picture")
        when {
            picture != null -> {
                val (image, gone) = shot(picture, null, 160)
                Box(Modifier.size(40.dp).clip(RoundedCornerShape(9.dp)).background(if (gone) Color.Transparent else colors.raised), Alignment.Center) {
                    if (image != null) Image(image, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop) else if (gone) FileIcon(picture)
                }
            }
            item["file"] != null -> FileIcon(item.text("file"), size = 20.dp)
            item["icon"] != null -> Icon(item.text("icon"), size = 20.dp, color = tint ?: colors.muted)
        }
        Column(Modifier.weight(1f).padding(vertical = 7.dp)) {
            val color = if (item.flag("dim") || done == true) colors.faint else colors.text
            Txt(item.text("title"), size = 15.5.sp, color = color, lines = 2, height = 1.3.em)
            item.some("detail")?.let { Txt(it, size = 13.sp, color = colors.muted, lines = 1) }
        }
        when (item.text("state")) {
            "working" -> Working()
            "waiting" -> Dot(colors.working, label = "Waits")
            "failed" -> Dot(colors.removed, label = "Failed")
            "done" -> Dot(colors.added, label = "Done")
        }
        Mark(item["badge"])
        item.some("note")?.let { Txt(it, size = 13.sp, color = colors.faint, lines = 1) }
        if (menu != null) RoundButton("more", "What can be done with it", Modifier.width(36.dp), 32.dp, 17.dp, color = colors.faint, onTap = menu) else Spacer(Modifier.width(8.dp))
    }
}

@Composable
private fun Mark(badge: JsonElement?) {
    if (badge is JsonObject) Badge(Part(badge)) else if (badge != null) Badge(Part(JsonObject(mapOf("text" to badge))))
}

/** What stands in a cell, and how. */
private fun cell(row: JsonElement?, ix: Int): Pair<String, Part?> {
    val cells = row as? JsonArray ?: (row as? JsonObject)?.get("cells") as? JsonArray
    val cell = cells?.getOrNull(ix)
    return if (cell is JsonObject) Part(cell).let { said(it["text"]) to it } else said(cell) to null
}

@Composable
fun Grid(part: Part, at: String, modifier: Modifier) {
    val held = LocalHeld.current
    val list = held.list(at)
    val rows = rows(part, "rows", list)
    val columns = part.list("columns").map { if (it is JsonObject) Part(it) else Part(JsonObject(mapOf("title" to it))) }
    val titles = columns.map { it.text("title") }
    // They only become wider, as others are scrolled to.
    val letters = remember(at, titles) { IntArray(columns.size) { maxOf(titles[it].length + (if (part["sort"] != null) 3 else 1), columns[it].number("width")?.toInt() ?: 4) } }
    val first = list.firstVisibleItemIndex
    for (ix in first until minOf(first + 30, rows.count)) for (nth in columns.indices) letters[nth] = maxOf(letters[nth], cell(rows[ix], nth).first.length.coerceAtMost(40))
    BoxWithConstraints((if (part.grow) modifier.fillMaxSize() else modifier.fillMaxWidth().heightIn(max = 480.dp)).lit(Lit.Card, RoundedCornerShape(16.dp))) {
        val own = letters.sumOf { it * 8 + 24 }.dp
        val whole = maxOf(own, maxWidth)
        // What is left over goes to the first one with words in it: numbers stay together.
        val roomy = columns.indexOfFirst { it.text("align") != "end" && !it.flag("mono") }.let { if (it < 0) columns.lastIndex else it }
        fun wide(nth: Int) = (letters[nth] * 8 + 24).dp + if (nth == roomy) whole - own else 0.dp
        Column(Modifier.horizontalScroll(rememberScrollState()).width(whole)) {
            Row(Modifier.height(40.dp), verticalAlignment = Alignment.CenterVertically) {
                columns.forEachIndexed { nth, column ->
                    val sorted = column.some("sorted")
                    val by = column["id"] ?: JsonPrimitive(titles[nth])
                    Row(
                        Modifier.width(wide(nth)).then(part["sort"]?.let { Modifier.tap { held.act(it, by) } } ?: Modifier).padding(horizontal = 12.dp, vertical = 9.dp),
                        Arrangement.spacedBy(4.dp, if (column.text("align") == "end") Alignment.End else Alignment.Start), Alignment.CenterVertically,
                    ) {
                        Txt(titles[nth], Modifier.weight(1f, fill = false), size = 13.sp, weight = FontWeight.Medium, color = if (sorted != null) colors.text else colors.muted, lines = 1)
                        if (sorted != null) Icon(if (sorted == "down") "arrow-down" else "arrow-up", size = 12.dp)
                    }
                }
            }
            Rule()
            if (rows.count == 0) Txt(part.some("empty") ?: "No rows", Modifier.padding(24.dp), color = colors.faint)
            LazyColumn(Modifier.weight(1f, fill = part.grow), list) {
                items(rows.count, { rows.name(it) }) { ix ->
                    val row = rows[ix]
                    val item = remember(row) { (row as? JsonObject)?.let(::Part) }
                    val press = held.press(part, item, ix)
                    val menu = item?.parts("menu").orEmpty()
                    val isChosen = part["chosen"] != null && part["chosen"] == (item?.get("id") ?: JsonPrimitive(ix))
                    val back = if (isChosen) colors.accent.copy(alpha = 0.2f) else if (ix % 2 == 1) colors.hover else Color.Transparent
                    Row(
                        Modifier.width(whole).background(back)
                            .then(if (press != null || menu.isNotEmpty()) Modifier.press(RoundedCornerShape(0.dp), if (menu.isEmpty()) null else ({ held.menu("", menu) })) { press?.invoke() } else Modifier)
                            .height(40.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        columns.forEachIndexed { nth, column ->
                            val (text, how) = cell(row, nth)
                            val color = how?.let { tone(it.text("tone")) } ?: colors.soft
                            Row(
                                Modifier.width(wide(nth)).padding(horizontal = 12.dp),
                                Arrangement.spacedBy(6.dp, if (column.text("align") == "end") Alignment.End else Alignment.Start), Alignment.CenterVertically,
                            ) {
                                how?.some("icon")?.let { Icon(it, size = 14.dp, color = color) }
                                Txt(
                                    text.replace('\n', ' '), size = 13.5.sp, color = color, lines = 1, family = if (column.flag("mono")) Mono else FontFamily.Default,
                                    weight = if (how?.flag("strong") == true) FontWeight.Medium else FontWeight.Normal,
                                )
                            }
                        }
                    }
                }
            }
        }
    }
}

/** Columns that one swipes through. A card goes to another by its menu. */
@Composable
fun Board(part: Part, at: String, modifier: Modifier) = BoxWithConstraints(modifier) {
    val held = LocalHeld.current
    val columns = part.parts("columns")
    val place = held.list(at)
    val wide = minOf(maxWidth * 0.86f, 330.dp)
    LazyRow(Modifier.fillMaxSize(), place, horizontalArrangement = Arrangement.spacedBy(10.dp), flingBehavior = rememberSnapFlingBehavior(place)) {
        items(columns.size, { it }) { nth ->
            val column = columns[nth]
            val cards = column.parts("items")
            Column(Modifier.width(wide).fillMaxHeight().clip(RoundedCornerShape(18.dp)).background(colors.hover)) {
                Row(Modifier.height(48.dp).padding(start = 15.dp, end = 4.dp), Arrangement.spacedBy(9.dp), Alignment.CenterVertically) {
                    Dot(tone(column.text("tone")) ?: colors.muted, 8.dp)
                    Txt(column.text("title"), weight = FontWeight.Medium, lines = 1)
                    Txt("${cards.size}", Modifier.weight(1f), color = colors.faint)
                    part["add"]?.let { RoundButton("plus", "Add to ${column.text("title")}", glyph = 17.dp) { held.act(it, column["id"]) } }
                }
                LazyColumn(Modifier.weight(1f), held.list("$at/${column.id}"), contentPadding = PaddingValues(start = 9.dp, end = 9.dp, bottom = 12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    items(cards.size, { "${cards[it].id} ${cards.take(it).count { card -> card.id == cards[it].id }}" }) { ix ->
                        val card = cards[ix]
                        val menu = columns.filter { it.id != column.id && part["move"] != null }.map { to ->
                            Part(JsonObject(mapOf("title" to JsonPrimitive("Move to ${to.text("title")}"), "icon" to JsonPrimitive("right"), "to" to (to["id"] ?: JsonPrimitive("")))))
                        } + card.parts("menu")
                        val open = {
                            held.menu(card.text("title"), menu) { pick ->
                                val to = pick["to"] ?: return@menu held.act(pick["do"])
                                held.act(part["move"], JsonObject(mapOf("id" to (card["id"] ?: JsonPrimitive("")), "to" to to, "at" to JsonPrimitive(0))))
                            }
                        }
                        Column(
                            Modifier.animateItem(glide(), glide(), glide()).fillMaxWidth().tap(shrink = 0.98f, onHold = open) { held.press(part, card, ix)?.invoke() ?: open() }
                                .lit(Lit.Card, RoundedCornerShape(15.dp)).padding(start = 14.dp, end = 4.dp, top = 6.dp, bottom = 11.dp),
                            Arrangement.spacedBy(5.dp),
                        ) {
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                Txt(card.text("title"), Modifier.weight(1f).padding(top = 5.dp), size = 15.5.sp)
                                if (menu.isNotEmpty()) RoundButton("more", "Move it, and more", size = 32.dp, glyph = 17.dp, color = colors.faint, onTap = open)
                            }
                            card.some("detail")?.let { Txt(it, Modifier.padding(end = 10.dp), size = 13.5.sp, color = colors.muted, lines = 4) }
                            if (card["badge"] != null || card["note"] != null) Row(Modifier, Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
                                Mark(card["badge"])
                                card.some("note")?.let { Txt(it, size = 13.sp, color = colors.faint, lines = 1) }
                            }
                        }
                    }
                }
            }
        }
    }
}
