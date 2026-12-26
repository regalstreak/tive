package app.tive

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.runtime.withFrameMillis
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.text.TextLayoutResult

/** Whether this is part of an answer that is being written. */
val LocalWriting = staticCompositionLocalOf { false }

private const val FADE = 220L

val LocalSavesPower = androidx.compose.runtime.staticCompositionLocalOf { false }

/** Lets words that are added to a text fade in. */
class Fresh {
    private var length = -1
    /** From where on, since when, in the time of frames. */
    private val added = ArrayDeque<Pair<IntRange, Long>>()
    private var now by mutableLongStateOf(0L)
    var layout: TextLayoutResult? = null

    val isFading get() = added.isNotEmpty()

    fun become(next: Int, isNew: Boolean) {
        val before = if (length < 0 && !isNew) next else length.coerceAtLeast(0)
        // What was caught up with at once is not news.
        if (next > before && next - before < 240) added.addLast(before until next to 0L)
        length = next
    }

    suspend fun fade() {
        while (added.isNotEmpty()) withFrameMillis { time ->
            for (ix in added.indices) if (added[ix].second == 0L) added[ix] = added[ix].first to time
            while (added.isNotEmpty() && time - added.first().second > FADE) added.removeFirst()
            now = time
        }
    }

    /** The page is drawn over them, less and less. */
    fun modifier(page: androidx.compose.ui.graphics.Color) = Modifier.drawWithContent {
        drawContent()
        val time = now
        val layout = layout ?: return@drawWithContent
        val end = layout.layoutInput.text.length
        for ((range, since) in added) {
            val there = if (since == 0L) 0f else ((time - since).toFloat() / FADE).coerceIn(0f, 1f)
            val (from, to) = range.first.coerceAtMost(end) to (range.last + 1).coerceAtMost(end)
            if (from < to && there < 1f) drawPath(layout.getPathForRange(from, to), page, alpha = 1f - there)
        }
    }
}

@Composable
fun rememberFresh(length: Int): Fresh? {
    val writing = LocalWriting.current
    // Words simply appear while the phone saves power.
    if (LocalSavesPower.current) return null
    val fresh = remember { Fresh().also { if (!writing) it.become(length, false) } }
    remember(length) { fresh.become(length, writing) }
    LaunchedEffect(length) { fresh.fade() }
    return fresh.takeIf { writing || it.isFading }
}
