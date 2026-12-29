package app.tive

import android.content.Context
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.exoplayer.ExoPlayer
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** Plays the sounds that answers name, one at a time. It goes on while its message scrolls away, and ends with the chat. */
class Songs(private val context: Context, private val store: Store) {
    /** The one that was played last, by message and path. */
    var key by mutableStateOf<String?>(null)
        private set
    var plays by mutableStateOf(false)
        private set
    var why by mutableStateOf<String?>(null)
        private set
    private var player: ExoPlayer? = null
    private val scope = MainScope()

    val now get() = player?.currentPosition ?: 0L
    val length get() = player?.duration?.coerceAtLeast(0) ?: 0L

    fun toggle(wanted: String, path: String) {
        val known = player
        if (known == null || wanted != key || why != null) return start(wanted, path)
        if (known.playbackState == Player.STATE_ENDED) known.seekTo(0)
        if (known.playWhenReady && plays) known.pause() else known.play()
    }

    private fun start(wanted: String, path: String) {
        stop()
        key = wanted
        val next = ExoPlayer.Builder(context).setHandleAudioBecomingNoisy(true).build()
        val sound = AudioAttributes.Builder().setUsage(C.USAGE_MEDIA).setContentType(C.AUDIO_CONTENT_TYPE_MUSIC).build()
        // Whatever else plays on the phone makes room for it, and it for that.
        next.setAudioAttributes(sound, true)
        next.addListener(object : Player.Listener {
            override fun onIsPlayingChanged(isPlaying: Boolean) {
                if (player === next) plays = isPlaying
            }

            override fun onPlayerError(error: PlaybackException) {
                if (player === next) why = if (!store.connected) "Your computer cannot be reached" else "It cannot be played here"
            }
        })
        player = next
        scope.launch {
            val address = withContext(Dispatchers.IO) { store.address(store.thing(path)) }
            if (player !== next) return@launch
            if (address == null) why = "Your computer cannot be reached" else {
                next.setMediaItem(MediaItem.fromUri(address))
                next.prepare()
                next.play()
            }
        }
    }

    fun go(to: Long) {
        player?.seekTo(to)
    }

    fun hold() {
        player?.pause()
    }

    fun stop() {
        player?.release()
        player = null
        key = null
        plays = false
        why = null
    }
}

/** A sound in an answer: play it, see how far it is, and go elsewhere in it. */
@Composable
fun Song(store: Store, of: String, path: String, about: String) {
    val songs = store.songs
    val key = "$of/$path"
    val isIt = songs.key == key
    val plays = isIt && songs.plays
    var now by remember(key) { mutableLongStateOf(0L) }
    var length by remember(key) { mutableLongStateOf(0L) }
    var held by remember(key) { mutableStateOf<Float?>(null) }
    LaunchedEffect(key, isIt, plays) {
        if (!isIt) now = 0L
        while (isIt) {
            now = songs.now
            length = songs.length
            if (!plays && length > 0) break
            delay(200)
        }
    }
    // Nobody hears it who has left the app.
    LaunchedEffect(store.isInFront) { if (!store.isInFront) songs.hold() }
    Row(
        Modifier.widthIn(max = 440.dp).fillMaxWidth().lit(Lit.Card, RoundedCornerShape(16.dp)).padding(start = 6.dp, end = 14.dp, top = 6.dp, bottom = 6.dp),
        Arrangement.spacedBy(6.dp), Alignment.CenterVertically,
    ) {
        RoundButton(if (plays) "pause" else "play", if (plays) "Pause" else "Play", size = 44.dp, color = colors.text) { songs.toggle(key, path) }
        Column(Modifier.weight(1f)) {
            Txt(about, size = 15.sp, lines = 1)
            val why = songs.why.takeIf { isIt }
            if (why != null) Box(Modifier.height(26.dp), Alignment.CenterStart) { Txt(why, size = 12.5.sp, color = colors.soft, lines = 1) }
            else Row(Modifier.height(26.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
                val share = held ?: if (isIt && length > 0) (now.toFloat() / length).coerceIn(0f, 1f) else 0f
                val (track, done) = colors.active to colors.accent
                val known by rememberUpdatedState(if (isIt) length else 0L)
                Canvas(
                    Modifier.weight(1f).fillMaxHeight().semantics { contentDescription = "Position" }.pointerInput(key) {
                        awaitEachGesture {
                            val down = awaitFirstDown()
                            if (known <= 0) return@awaitEachGesture
                            down.consume()
                            var at = (down.position.x / size.width).coerceIn(0f, 1f)
                            held = at
                            do {
                                val event = awaitPointerEvent()
                                val change = event.changes.first()
                                change.consume()
                                at = (change.position.x / size.width).coerceIn(0f, 1f)
                                held = at
                            } while (event.changes.any { it.pressed })
                            now = (at * known).toLong()
                            songs.go(now)
                            held = null
                        }
                    },
                ) {
                    val high = 4.dp.toPx()
                    val (top, round) = (size.height - high) / 2 to CornerRadius(high / 2)
                    drawRoundRect(track, Offset(0f, top), Size(size.width, high), round)
                    drawRoundRect(done, Offset(0f, top), Size(size.width * share, high), round)
                    if (known > 0) drawCircle(done, 6.dp.toPx(), Offset(size.width * share, size.height / 2))
                }
                val at = held?.let { (it * length).toLong() } ?: now
                Txt(if (isIt && length > 0) "${clock(at)} / ${clock(length)}" else clock(0), size = 12.sp, color = colors.faint, lines = 1)
            }
        }
    }
}
