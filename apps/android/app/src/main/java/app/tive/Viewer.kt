package app.tive

import android.app.Activity
import android.content.pm.ActivityInfo
import android.graphics.Bitmap
import android.graphics.ImageDecoder
import android.graphics.drawable.Animatable as Moving
import android.graphics.drawable.Drawable
import android.graphics.pdf.PdfRenderer
import android.os.ParcelFileDescriptor
import android.widget.ImageView
import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.animate
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculateCentroid
import androidx.compose.foundation.gestures.calculatePan
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.PointerInputScope
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChanged
import androidx.compose.ui.input.pointer.util.VelocityTracker
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.media3.common.MediaItem
import androidx.media3.common.PlaybackException
import androidx.media3.common.PlaybackParameters
import androidx.media3.common.Player
import androidx.media3.common.VideoSize
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.ui.compose.PlayerSurface
import java.net.HttpURLConnection
import java.net.URL
import java.nio.ByteBuffer
import kotlin.math.abs
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

/** How something is looked at on all of the screen. */
enum class Sort { Picture, Film, Sound, Pages }

fun lookOf(name: String) = when (name.substringAfterLast('.', "").lowercase()) {
    "png", "jpg", "jpeg", "gif", "webp", "bmp", "ico", "heic", "heif", "avif", "tif", "tiff", "svg", "psd", "icns" -> Sort.Picture
    "mp4", "m4v", "mov", "webm", "mkv", "avi" -> Sort.Film
    "mp3", "m4a", "aac", "wav", "flac", "ogg", "oga", "opus", "aiff", "aif" -> Sort.Sound
    "pdf" -> Sort.Pages
    else -> null
}

/** What is looked at, and what is beside it. */
class Viewing(val all: List<Thing>, val at: Int)

/** Over everything: pictures, films, sounds and pages of the computer. A finger pulls it down to put it away. */
@Composable
fun Viewer(store: Store, nav: Navigator) {
    val viewing = store.viewing
    var shown by remember { mutableStateOf(viewing) }
    val at = remember { bounded(0f) }
    var pulled by remember { mutableFloatStateOf(0f) }
    LaunchedEffect(viewing) {
        if (viewing != null) {
            shown = viewing
            pulled = 0f
            at.animateTo(1f, glide())
        } else {
            at.animateTo(0f, glide())
            shown = null
        }
    }
    val now = shown ?: return
    val scope = rememberCoroutineScope()
    val activity = LocalContext.current as Activity
    // The controls go when nobody needs them.
    var bare by remember(now) { mutableStateOf(false) }
    var sideways by remember(now) { mutableStateOf(false) }
    val close = { store.viewing = null }
    BackHandler(viewing != null) { if (sideways) sideways = false else close() }
    DisposableEffect(sideways) {
        val bars = WindowCompat.getInsetsController(activity.window, activity.window.decorView)
        bars.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        // Only here: the system explains itself at length to whoever sees its bars go for the first time.
        if (sideways) bars.hide(WindowInsetsCompat.Type.systemBars())
        onDispose { bars.show(WindowInsetsCompat.Type.systemBars()) }
    }
    DisposableEffect(sideways) {
        activity.requestedOrientation = if (sideways) ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE else ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
        onDispose { activity.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED }
    }
    val away = (pulled / with(LocalDensity.current) { 320.dp.toPx() }).coerceIn(0f, 1f)
    CompositionLocalProvider(LocalColors provides Dark) {
        Box(Modifier.fillMaxSize().graphicsLayer { alpha = at.value }.background(Color.Black.copy(alpha = 1f - 0.7f * away)).solid()) {
            val pager = rememberPagerState(now.at) { now.all.size }
            val zoom = remember(now) { mutableStateMapOf<Int, Zoom>() }
            val current = zoom[pager.currentPage]
            LaunchedEffect(pager.settledPage) { zoom.filterKeys { it != pager.settledPage }.values.forEach { it.reset() } }
            HorizontalPager(
                pager, Modifier.fillMaxSize().graphicsLayer {
                    translationY = pulled
                    val by = 0.94f + 0.06f * at.value - 0.12f * away
                    scaleX = by
                    scaleY = by
                },
                beyondViewportPageCount = 1, pageSpacing = 20.dp, userScrollEnabled = current == null || current.scale <= 1.01f,
            ) { page ->
                val thing = now.all[page]
                val isHere = page == pager.settledPage
                val held = zoom.getOrPut(page) { Zoom() }
                val reach = Modifier.zooms(
                    held, onTap = { bare = !bare }, onPull = { pulled = it.coerceAtLeast(0f) },
                    onLetGo = { speed ->
                        if (pulled > 260f || speed > 1400f) close()
                        else scope.launch { animate(pulled, 0f, speed, glide()) { value, _ -> pulled = value } }
                    },
                )
                when (lookOf(thing.name)) {
                    Sort.Film -> Player(store, thing, isHere, bare, sideways, reach, { bare = it }) { sideways = !sideways }
                    Sort.Sound -> Player(store, thing, isHere, false, false, reach, null, null)
                    Sort.Pages -> Pages(store, thing) { bare = !bare }
                    else -> Shot(store, thing, held, reach)
                }
            }
            val thing = now.all[pager.currentPage.coerceIn(now.all.indices)]
            AnimatedVisibility(!bare && away == 0f, Modifier.align(Alignment.TopCenter), fadeIn(glide()), fadeOut(glide())) {
                Head(store, nav, thing, if (now.all.size > 1) "${pager.currentPage + 1} of ${now.all.size}" else null, close)
            }
        }
    }
}

/** What it is, and what can be done with it. */
@Composable
private fun Head(store: Store, nav: Navigator, thing: Thing, count: String?, onClose: () -> Unit) {
    val context = LocalContext.current
    val save = store.saves.of(thing)
    Row(
        Modifier.fillMaxWidth().background(Brush.verticalGradient(listOf(Color.Black.copy(alpha = 0.75f), Color.Transparent)))
            .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal))
            .padding(start = 4.dp, end = 6.dp, top = 4.dp, bottom = 18.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        RoundButton("close", "Close", glyph = 18.dp, color = Color.White, onTap = onClose)
        Column(Modifier.weight(1f).padding(horizontal = 4.dp)) {
            Txt(thing.name, weight = FontWeight.Medium, lines = 1)
            val under = when {
                save?.saved != null -> "In Downloads"
                save != null -> if (save.size == 0L) "Saving…" else "Saving ${save.got * 100 / save.size}% of ${megabytes(save.size)}"
                else -> count
            }
            if (under != null) Txt(under, size = 12.5.sp, color = if (save == null) colors.muted else colors.accent, lines = 1)
        }
        // By its path, as an agent looks at it on the computer.
        if (thing.blob == null && thing.entry == null) RoundButton("send", "Add to the message", color = Color.White) {
            draft.put("${draft.text}@${thing.path} ")
            store.viewing = null
            nav.place = null
        }
        RoundButton("share", "Share", color = Color.White) { store.saves.hand(context, thing, true) }
        if (thing.blob == null) RoundButton("open", "Open in another app", color = Color.White) { store.saves.hand(context, thing, false) }
        val (icon, label) = if (save == null) "download" to "Save to Downloads" else if (save.saved == null) "close" to "Stop saving" else "check" to "Show it in Downloads"
        RoundButton(icon, label, color = Color.White) {
            if (save == null) store.saves.start(thing) else if (save.saved == null) store.saves.cancel(save) else store.saves.show(context, save)
        }
    }
}

/** How close one looks, and where. */
class Zoom {
    var scale by mutableFloatStateOf(1f)
    var offset by mutableStateOf(Offset.Zero)

    fun reset() {
        scale = 1f
        offset = Offset.Zero
    }

    fun by(change: Float, pan: Offset, center: Offset, width: Int, height: Int) {
        val next = (scale * change).coerceIn(1f, 8f)
        val middle = Offset(width / 2f, height / 2f)
        // What is between the fingers stays there.
        val at = (center - middle - offset) / scale
        keep(center - middle - at * next + pan, next, width, height)
    }

    fun keep(to: Offset, next: Float, width: Int, height: Int) {
        scale = next
        val (x, y) = width * (next - 1) / 2 to height * (next - 1) / 2
        offset = Offset(to.x.coerceIn(-x, x), to.y.coerceIn(-y, y))
    }

    suspend fun turn(center: Offset, width: Int, height: Int) {
        val (from, start) = scale to offset
        val next = if (scale > 1.05f) 1f else 2.6f
        val middle = Offset(width / 2f, height / 2f)
        val end = if (next == 1f) Offset.Zero else (middle - center) * (next - 1)
        animate(0f, 1f, 0f, glide()) { share, _ -> keep(start + (end - start) * share, from + (next - from) * share, width, height) }
    }
}

/** Two fingers bring it closer, one moves it around then; as it is, one pulls it down. The rest is for the pages beside it. */
private fun Modifier.zooms(zoom: Zoom, onTap: () -> Unit, onPull: (Float) -> Unit, onLetGo: (Float) -> Unit) = composed {
    val scope = rememberCoroutineScope()
    pointerInput(zoom) { followFingers(zoom, onPull, onLetGo) }
        .pointerInput(zoom) { detectTapGestures(onDoubleTap = { at -> scope.launch { zoom.turn(at, size.width, size.height) } }) { onTap() } }
}

private suspend fun PointerInputScope.followFingers(zoom: Zoom, onPull: (Float) -> Unit, onLetGo: (Float) -> Unit) = awaitEachGesture {
    awaitFirstDown(requireUnconsumed = false)
    var moved = Offset.Zero
    var pulls = false
    var closer = false
    val speed = VelocityTracker()
    do {
        val event = awaitPointerEvent()
        val pan = event.calculatePan()
        if (event.changes.count { it.pressed } > 1 || zoom.scale > 1.01f) {
            closer = true
            val center = event.calculateCentroid(useCurrent = false)
            if (center != Offset.Unspecified) zoom.by(event.calculateZoom(), pan, center, size.width, size.height)
            event.changes.forEach { if (it.positionChanged()) it.consume() }
        } else if (!closer) {
            moved += pan
            event.changes.firstOrNull()?.let { speed.addPosition(it.uptimeMillis, it.position) }
            if (!pulls && moved.y > viewConfiguration.touchSlop && moved.y > abs(moved.x) * 1.3f && event.changes.none { it.isConsumed }) pulls = true
            if (pulls) {
                onPull(moved.y)
                event.changes.forEach { it.consume() }
            }
        }
    } while (event.changes.any { it.pressed })
    if (pulls) onLetGo(speed.calculateVelocity().y)
}

private fun load(address: String): ByteArray {
    val asked = URL(address).openConnection() as HttpURLConnection
    asked.connectTimeout = 15_000
    asked.readTimeout = 40_000
    try {
        if (asked.responseCode != 200) throw Unreadable("It cannot be shown here")
        return asked.inputStream.use { it.readBytes() }
    } finally {
        asked.disconnect()
    }
}

/** Turned the right way up, and no larger than any screen can make use of. */
private fun decode(bytes: ByteArray, most: Int): Drawable = ImageDecoder.decodeDrawable(ImageDecoder.createSource(ByteBuffer.wrap(bytes))) { decoder, about, _ ->
    val large = maxOf(about.size.width, about.size.height)
    if (large > most) decoder.setTargetSize((about.size.width.toLong() * most / large).toInt().coerceAtLeast(1), (about.size.height.toLong() * most / large).toInt().coerceAtLeast(1))
    decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
}

@Composable
private fun Shot(store: Store, thing: Thing, zoom: Zoom, reach: Modifier) {
    var shot by remember(thing) { mutableStateOf<Drawable?>(null) }
    var why by remember(thing) { mutableStateOf<String?>(null) }
    var again by remember { mutableIntStateOf(0) }
    LaunchedEffect(thing, again) {
        why = null
        withContext(Dispatchers.IO) {
            // A small one is there at once, and one of a kind that phones do not know is drawn by the computer.
            val quick = if (thing.blob != null) null else runCatching { decode(load(store.address(thing, 1400)!!), 1400) }.getOrNull()
            if (quick != null) shot = quick
            val full = runCatching { decode(if (thing.blob != null) store.bytes(thing.blob)!! else load(store.address(thing)!!), 4096) }
            full.getOrNull()?.let { shot = it }
            if (shot == null) why = if (store.connected) "It cannot be shown here" else "Your computer cannot be reached"
        }
    }
    Box(Modifier.fillMaxSize().then(reach), Alignment.Center) {
        val now = shot
        val closer = Modifier.fillMaxSize().graphicsLayer {
            scaleX = zoom.scale
            scaleY = zoom.scale
            translationX = zoom.offset.x
            translationY = zoom.offset.y
        }
        when {
            now is Moving -> AndroidView({ ImageView(it) }, closer.semantics { contentDescription = thing.name }) { view ->
                if (view.drawable !== now) {
                    view.setImageDrawable(now)
                    now.start()
                }
            }
            now != null -> {
                val bitmap = remember(now) { (now as? android.graphics.drawable.BitmapDrawable)?.bitmap?.asImageBitmap() }
                if (bitmap != null) Image(bitmap, thing.name, closer, contentScale = ContentScale.Fit)
            }
            why != null -> Failed(why!!) { again++ }
            else -> Working()
        }
    }
}

@Composable
private fun Failed(why: String, onAgain: () -> Unit) = Column(Modifier.padding(32.dp), Arrangement.spacedBy(14.dp), Alignment.CenterHorizontally) {
    Txt(why, color = colors.soft, align = TextAlign.Center)
    Pill("Try again", height = 40.dp, onTap = onAgain)
}

private fun clock(ms: Long): String {
    val seconds = (ms / 1000).coerceAtLeast(0)
    val (h, m, s) = Triple(seconds / 3600, seconds / 60 % 60, seconds % 60)
    return if (h > 0) "%d:%02d:%02d".format(h, m, s) else "%d:%02d".format(m, s)
}

/** Films and sounds. They come in parts as they are played, so even a long one starts at once. */
@androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)
@Composable
private fun Player(
    store: Store, thing: Thing, isHere: Boolean, bare: Boolean, sideways: Boolean, reach: Modifier,
    onBare: ((Boolean) -> Unit)?, onTurn: (() -> Unit)?,
) {
    val context = LocalContext.current
    val view = LocalView.current
    val isSound = onTurn == null
    // For gestures that outlive the moment they were made in.
    val isBare by rememberUpdatedState(bare)
    val player = remember(thing) {
        ExoPlayer.Builder(context).setSeekBackIncrementMs(10_000).setSeekForwardIncrementMs(10_000).setHandleAudioBecomingNoisy(true).build().apply {
            val sound = androidx.media3.common.AudioAttributes.Builder().setUsage(androidx.media3.common.C.USAGE_MEDIA)
                .setContentType(if (isSound) androidx.media3.common.C.AUDIO_CONTENT_TYPE_MUSIC else androidx.media3.common.C.AUDIO_CONTENT_TYPE_MOVIE).build()
            setAudioAttributes(sound, true)
        }
    }
    var plays by remember(player) { mutableStateOf(false) }
    var waits by remember(player) { mutableStateOf(true) }
    var ended by remember(player) { mutableStateOf(false) }
    var why by remember(player) { mutableStateOf<String?>(null) }
    var shape by remember(player) { mutableFloatStateOf(16f / 9f) }
    var speed by remember(player) { mutableFloatStateOf(1f) }
    var silent by remember(player) { mutableStateOf(false) }
    DisposableEffect(player) {
        val hears = object : Player.Listener {
            override fun onIsPlayingChanged(isPlaying: Boolean) {
                plays = isPlaying
                view.keepScreenOn = isPlaying
            }
            override fun onPlaybackStateChanged(state: Int) {
                waits = state == Player.STATE_BUFFERING || state == Player.STATE_IDLE
                ended = state == Player.STATE_ENDED
            }
            override fun onVideoSizeChanged(size: VideoSize) {
                if (size.height > 0) shape = size.width * size.pixelWidthHeightRatio / size.height
            }
            override fun onPlayerError(error: PlaybackException) {
                why = when {
                    !store.connected -> "Your computer cannot be reached"
                    error.errorCode in 3000..4999 -> "This phone cannot play this kind. Another app may"
                    else -> "It could not be played"
                }
            }
        }
        player.addListener(hears)
        onDispose {
            view.keepScreenOn = false
            player.release()
        }
    }
    val begin = {
        why = null
        val address = store.address(thing)
        if (address == null) why = "Your computer cannot be reached" else {
            player.setMediaItem(MediaItem.fromUri(address), player.currentPosition)
            player.prepare()
        }
    }
    LaunchedEffect(player) { begin() }
    LaunchedEffect(player, isHere) { if (isHere) player.play() else player.pause() }
    // Nobody hears it who has left the app.
    LaunchedEffect(store.isInFront) { if (!store.isInFront) player.pause() }
    // Once it runs, the picture has all of the screen.
    LaunchedEffect(plays, bare) {
        if (plays && !bare && onBare != null) {
            delay(3200)
            onBare(true)
        }
    }
    val toggle = {
        if (ended) player.seekTo(0)
        if (plays) player.pause() else player.play()
    }
    Box(Modifier.fillMaxSize().then(reach), Alignment.Center) {
        if (isSound) {
            Column(Modifier.padding(bottom = 120.dp), Arrangement.spacedBy(20.dp), Alignment.CenterHorizontally) {
                Box(Modifier.size(148.dp).lit(Lit.Card, RoundedCornerShape(34.dp)), Alignment.Center) { FileIcon(thing.name, size = 62.dp) }
                Txt(thing.name, Modifier.padding(horizontal = 40.dp), size = 18.sp, weight = FontWeight.Medium, lines = 2, align = TextAlign.Center)
            }
        } else {
            PlayerSurface(player, Modifier.aspectRatio(shape).semantics { contentDescription = thing.name })
            // A tap on either side goes back or on by ten seconds, as everywhere.
            Row(Modifier.fillMaxSize()) {
                for (goesBack in listOf(true, false)) Box(
                    Modifier.weight(1f).fillMaxHeight().pointerInput(player) {
                        detectTapGestures(onDoubleTap = {
                            if (goesBack) player.seekBack() else player.seekForward()
                            store.feel(Feel.Step)
                        }) { onBare?.invoke(!isBare) }
                    },
                )
            }
        }
        if (why != null) return@Box Failed(why!!) { begin(); player.play() }
        if (waits) Working(dot = 7.dp)
        AnimatedVisibility(!bare, Modifier.align(Alignment.BottomCenter), fadeIn(glide()), fadeOut(glide())) {
            Column(
                Modifier.fillMaxWidth().background(Brush.verticalGradient(listOf(Color.Transparent, Color.Black.copy(alpha = 0.8f))))
                    .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Bottom + WindowInsetsSides.Horizontal))
                    .padding(start = 18.dp, end = 18.dp, top = 40.dp, bottom = 10.dp),
            ) {
                Scrubber(player)
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    Box(Modifier.width(96.dp)) {
                        Box(Modifier.tap(label = "Speed") {
                            speed = when (speed) { 1f -> 1.5f; 1.5f -> 2f; 2f -> 0.5f; else -> 1f }
                            player.playbackParameters = PlaybackParameters(speed)
                        }.sizeIn(minWidth = 48.dp, minHeight = 48.dp), Alignment.CenterStart) {
                            Txt("${if (speed % 1f == 0f) speed.toInt().toString() else speed.toString()}×", size = 15.sp, weight = FontWeight.Medium, color = Color.White)
                        }
                    }
                    Gap()
                    RoundButton("skip-back", "Back ten seconds", glyph = 22.dp, color = Color.White) { player.seekBack() }
                    Spacer(Modifier.width(10.dp))
                    Box(Modifier.tap(label = if (plays) "Pause" else "Play", shrink = 0.9f, onTap = toggle).size(60.dp).bead(), Alignment.Center) {
                        Icon(if (plays) "pause" else "play", size = 26.dp, color = Color.White)
                    }
                    Spacer(Modifier.width(10.dp))
                    RoundButton("skip-forward", "On ten seconds", glyph = 22.dp, color = Color.White) { player.seekForward() }
                    Gap()
                    Row(Modifier.width(96.dp), Arrangement.End) {
                        RoundButton(if (silent) "mute" else "volume", if (silent) "Sound on" else "Sound off", color = Color.White) {
                            silent = !silent
                            player.volume = if (silent) 0f else 1f
                        }
                        if (onTurn != null) RoundButton(if (sideways) "shrink" else "grow", if (sideways) "Leave full screen" else "Full screen", color = Color.White, onTap = onTurn)
                    }
                }
            }
        }
    }
}

/** Where it is. Held, it goes along with the finger and the film with it. */
@Composable
private fun Scrubber(player: Player) {
    var now by remember { mutableLongStateOf(0L) }
    var length by remember { mutableLongStateOf(0L) }
    var ready by remember { mutableFloatStateOf(0f) }
    var held by remember { mutableStateOf<Float?>(null) }
    LaunchedEffect(player) {
        while (true) {
            now = player.currentPosition
            length = player.duration.coerceAtLeast(0)
            ready = player.bufferedPercentage / 100f
            delay(if (player.isPlaying) 100 else 250)
        }
    }
    val share = held ?: if (length > 0) (now.toFloat() / length).coerceIn(0f, 1f) else 0f
    val thick by androidx.compose.animation.core.animateFloatAsState(if (held != null) 9f else 4.5f, glide(), label = "held")
    val seek = { to: Float -> if (length > 0) player.seekTo((to * length).toLong()) }
    Column {
        Canvas(
            Modifier.fillMaxWidth().height(36.dp).semantics { contentDescription = "Position" }.pointerInput(player) {
                awaitEachGesture {
                    val down = awaitFirstDown()
                    down.consume()
                    var told = 0L
                    held = (down.position.x / size.width).coerceIn(0f, 1f)
                    do {
                        val event = awaitPointerEvent()
                        val change = event.changes.first()
                        change.consume()
                        held = (change.position.x / size.width).coerceIn(0f, 1f)
                        if (change.uptimeMillis - told > 120) {
                            told = change.uptimeMillis
                            seek(held!!)
                        }
                    } while (event.changes.any { it.pressed })
                    seek(held!!)
                    now = (held!! * length).toLong()
                    held = null
                }
            },
        ) {
            val high = thick.dp.toPx()
            val top = (size.height - high) / 2
            val round = CornerRadius(high / 2)
            drawRoundRect(Color.White.copy(alpha = 0.2f), Offset(0f, top), Size(size.width, high), round)
            drawRoundRect(Color.White.copy(alpha = 0.22f), Offset(0f, top), Size(size.width * ready.coerceIn(0f, 1f), high), round)
            drawRoundRect(Color.White, Offset(0f, top), Size(size.width * share, high), round)
        }
        Row(Modifier.fillMaxWidth()) {
            Txt(clock(held?.let { (it * length).toLong() } ?: now), size = 12.5.sp, color = Color.White.copy(alpha = 0.8f))
            Gap()
            Txt(clock(length), size = 12.5.sp, color = Color.White.copy(alpha = 0.6f))
        }
    }
}

/** A PDF, page by page. Each is drawn when it comes into sight, as sharp as one looks. */
@Composable
private fun Pages(store: Store, thing: Thing, onTap: () -> Unit) {
    var book by remember(thing) { mutableStateOf<PdfRenderer?>(null) }
    var why by remember(thing) { mutableStateOf<String?>(null) }
    var got by remember(thing) { mutableStateOf(0L to 0L) }
    var again by remember { mutableIntStateOf(0) }
    LaunchedEffect(thing, again) {
        why = null
        runCatching {
            val file = store.saves.copy(thing) { now, size -> got = now to size }
            book = withContext(Dispatchers.IO) { PdfRenderer(ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY)) }
        }.onFailure { why = if (it is SecurityException) "It is locked with a password" else it.message ?: "It cannot be shown here" }
    }
    // One page at a time is all that it can open.
    val one = remember(thing) { Mutex() }
    DisposableEffect(book) {
        // Not whichever is there by the time this one goes.
        val held = book
        onDispose { runCatching { held?.close() } }
    }
    // Closed, it does not even say this any more.
    val count = remember(book) { book?.pageCount ?: 0 }
    val now = book
    if (now == null) {
        Box(Modifier.fillMaxSize(), Alignment.Center) {
            if (why != null) Failed(why!!) { again++ } else Column(horizontalAlignment = Alignment.CenterHorizontally) {
                Working()
                if (got.second > 0) Txt("${got.first * 100 / got.second}% of ${megabytes(got.second)}", Modifier.padding(top = 12.dp), size = 13.sp, color = colors.muted)
            }
        }
        return
    }
    var scale by remember { mutableFloatStateOf(1f) }
    val list = rememberLazyListState()
    val side = rememberScrollState()
    val screen = LocalConfiguration.current.screenWidthDp.dp
    Box(Modifier.fillMaxSize()) {
        LazyColumn(
            Modifier.fillMaxSize().horizontalScroll(side, enabled = scale > 1f)
                .pointerInput(Unit) {
                    awaitEachGesture {
                        awaitFirstDown(requireUnconsumed = false)
                        do {
                            val event = awaitPointerEvent()
                            if (event.changes.count { it.pressed } > 1) {
                                scale = (scale * event.calculateZoom()).coerceIn(1f, 4f)
                                event.changes.forEach { it.consume() }
                            }
                        } while (event.changes.any { it.pressed })
                    }
                }
                .pointerInput(Unit) { detectTapGestures(onDoubleTap = { scale = if (scale > 1.05f) 1f else 2f }) { onTap() } },
            list, contentPadding = PaddingValues(top = 112.dp, bottom = 60.dp), verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            items(count, { it }) { ix -> Page(now, one, ix, screen * scale) }
        }
        val at by remember { derivedStateOf { list.firstVisibleItemIndex + 1 } }
        Txt(
            "$at of $count",
            Modifier.align(Alignment.BottomCenter).navigationBarsPadding().padding(bottom = 14.dp).clip(CircleShape).background(Color(0xCC1A1A1C)).padding(horizontal = 12.dp, vertical = 5.dp),
            size = 12.5.sp, color = colors.soft,
        )
    }
}

@Composable
private fun Page(book: PdfRenderer, one: Mutex, ix: Int, width: androidx.compose.ui.unit.Dp) {
    val wide = with(LocalDensity.current) { width.roundToPx() }.coerceAtMost(4096)
    var shape by remember { mutableFloatStateOf(0.707f) }
    var drawn by remember { mutableStateOf<ImageBitmap?>(null) }
    LaunchedEffect(book, ix, wide) {
        // While fingers still move, what is there is stretched.
        if (drawn != null) delay(180)
        withContext(Dispatchers.Default) {
            one.withLock {
                runCatching {
                    book.openPage(ix).use { page ->
                        shape = page.width.toFloat() / page.height
                        val bitmap = Bitmap.createBitmap(wide, (wide / shape).toInt().coerceIn(1, 8192), Bitmap.Config.ARGB_8888)
                        bitmap.eraseColor(android.graphics.Color.WHITE)
                        page.render(bitmap, null, null, PdfRenderer.Page.RENDER_MODE_FOR_DISPLAY)
                        drawn = bitmap.asImageBitmap()
                    }
                }
            }
        }
    }
    Box(Modifier.width(width).aspectRatio(shape).background(Color.White)) {
        drawn?.let { Image(it, "Page ${ix + 1}", Modifier.fillMaxSize(), contentScale = ContentScale.FillBounds) }
    }
}
