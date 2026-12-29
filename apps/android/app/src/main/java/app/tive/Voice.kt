package app.tive

import android.Manifest
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.media.MediaRecorder
import android.os.Build
import android.os.SystemClock
import android.speech.RecognizerIntent
import android.util.Base64
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.content.ContextCompat
import androidx.core.net.toUri
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonPrimitive
import java.io.File
import java.util.UUID
import kotlin.math.log10
import androidx.compose.foundation.text.KeyboardOptions

/** How the computer writes down what is said. */
@Serializable
data class Speech(val model: String? = null, val news: String? = null, val tidy: Boolean = false, val words: List<String> = emptyList(), val models: List<SpeechModel> = emptyList())

@Serializable
data class SpeechModel(
    val id: String = "", val name: String = "", val detail: String = "", val place: String = "",
    /** `ready`, or what it lacks: `key`, `absent`, `loading`. */
    val state: String = "", val recommended: Boolean = false, val ownKey: Boolean = false, val size: Long = 0, val done: Long = 0,
)

/** How often the loudness is noted, for the wave. */
private const val BEAT = 50L
/** Someone who forgot about it should not fill the phone. */
private const val LONGEST = 10 * 60_000L
/** How often it is asked what comes next in talking, as in `tive_core::talk`. */
private const val TALKS = 200L
private const val TALK = "talk"
/** How long the recording that stands in for a microphone is taken to be. */
private const val SPOKEN = 3_000L

/**
 * Dictation: while someone speaks, a wave takes the place of the message box, and then what they said is in it.
 * The computer writes it down, so that every app does it equally well.
 */
class Voice(private val context: Context, private val store: Store) {
    enum class Stage { Listening, Writing, Failed }

    var stage by mutableStateOf<Stage?>(null)
        private set
    /** From 0 to 1, one for each beat, the latest last. */
    val levels = mutableStateListOf<Float>()
    var since by mutableLongStateOf(0L)
        private set
    /** Goes off without being looked at. */
    var sends by mutableStateOf(false)
        private set
    var problem by mutableStateOf("")
        private set

    /** The microphone was pressed before it was known what listens. */
    var isWanted by mutableStateOf(false)
    /** The user wants to talk back and forth, and the microphone is not on yet. */
    var wantsTalk by mutableStateOf(false)
    /** What goes on while they do: it listens, the agent works, or the answer is read out. */
    var talks by mutableStateOf<String?>(null)
        private set
    private var talking: Job? = null

    private var id = ""
    private var sid: String? = null
    private var recorder: MediaRecorder? = null
    private var beats: Job? = null
    private val file = File(context.cacheDir, "voice.m4a")
    private val scope = CoroutineScope(Dispatchers.Main.immediate)

    /** For looking at it in an emulator, which hears nothing: a recording put there by hand. Not in what is given to others. */
    private val played = File(context.filesDir, "mic.m4a").takeIf { BuildConfig.DEBUG && it.exists() }

    fun listen() {
        val made = if (played != null) null else runCatching {
            @Suppress("DEPRECATION")
            val recorder = if (Build.VERSION.SDK_INT >= 31) MediaRecorder(context) else MediaRecorder()
            this.recorder = recorder
            recorder.setAudioSource(MediaRecorder.AudioSource.VOICE_RECOGNITION)
            recorder.setOutputFormat(MediaRecorder.OutputFormat.MPEG_4)
            recorder.setAudioEncoder(MediaRecorder.AudioEncoder.AAC)
            recorder.setAudioChannels(1)
            // What the models are made for. More would only take longer to send.
            recorder.setAudioSamplingRate(16_000)
            recorder.setAudioEncodingBitRate(48_000)
            recorder.setOutputFile(file.path)
            recorder.prepare()
            recorder.start()
        }
        if (made?.isFailure == true) {
            letGo()
            store.toast = "The microphone is in use, or cannot be reached"
            return
        }
        id = UUID.randomUUID().toString()
        sid = store.open
        sends = false
        since = SystemClock.elapsedRealtime()
        levels.clear()
        stage = Stage.Listening
        store.feel(Feel.Step)
        store.request("speech_warm")
        if (wantsTalk) talkOn()
        beats = scope.launch {
            while (isActive) {
                delay(BEAT)
                val loudest = if (played != null) {
                    // Quiet when it is over, as whoever talks is.
                    if (SystemClock.elapsedRealtime() - since < SPOKEN) (0..9000).random() * (levels.size % 14).coerceAtMost(7) / 7 else 0
                } else runCatching { recorder?.maxAmplitude }.getOrNull() ?: 0
                levels += shown(loudest / 32768f)
                if (SystemClock.elapsedRealtime() - since > LONGEST) finish(false)
            }
        }
    }

    /** Sends what was said once it is quiet, reads the answer out, and listens again. */
    private fun talkOn() {
        wantsTalk = false
        talks = store.talk("start").third
        var chat = store.open
        talking?.cancel()
        talking = scope.launch {
            while (isActive) {
                delay(TALKS)
                // A new chat gets its name with what is said first.
                chat = chat ?: store.open
                if (chat != store.open) return@launch cancel()
                // It says why, and can be tried again.
                if (stage == Stage.Failed) return@launch endTalk()
                val level = if (stage == Stage.Listening) levels.takeLast((TALKS / BEAT).toInt()).maxOrNull() ?: 0f else null
                val (next, text, doing) = store.talk("next", level, stage == Stage.Writing, store.aloud.reads == TALK)
                talks = doing
                when (next) {
                    "listen" -> listen()
                    "send" -> finish(true)
                    "say" -> store.aloud.say(text.orEmpty(), TALK)
                    "end" -> { cancel(); text?.let { store.toast = it }; return@launch }
                }
            }
        }
    }

    /** The user wants to say something now, rather than hear the rest. */
    fun talkNow() {
        store.aloud.stop()
        talks = store.talk("now").third
        listen()
    }

    private fun endTalk() {
        wantsTalk = false
        if (talks == null) return
        talks = null
        store.talk("end")
        if (store.aloud.reads == TALK) store.aloud.stop()
        talking?.cancel()
        talking = null
    }

    /** Nobody is listened to out of sight. */
    fun leave() {
        finish(false)
        endTalk()
        store.aloud.stop()
    }

    private fun letGo() {
        beats?.cancel()
        // It throws when nothing was recorded yet.
        runCatching { recorder?.stop() }
        recorder?.release()
        recorder = null
    }

    fun finish(sends: Boolean) {
        // It is known by then whether it is to be sent.
        if (stage == Stage.Writing) this.sends = this.sends || sends
        if (stage != Stage.Listening) return
        letGo()
        // What goes into the message box is for the hands.
        if (sends && talks != null) store.talk("sent") else endTalk()
        this.sends = sends
        store.feel(Feel.Step)
        writeDown()
    }

    fun writeDown() {
        stage = Stage.Writing
        val asked = id
        scope.launch {
            val data = withContext(Dispatchers.IO) { runCatching { Base64.encodeToString((played ?: file).readBytes(), Base64.NO_WRAP) }.getOrNull() }
            if (asked != id || stage != Stage.Writing) return@launch
            if (data == null) return@launch cancel()
            store.request(
                "transcribe", "id" to JsonPrimitive(id), "sid" to sid?.let { JsonPrimitive(it) },
                "mime" to JsonPrimitive("audio/m4a"), "data" to JsonPrimitive(data), "model" to store.prefs.ownModel?.let(::JsonPrimitive),
            )
        }
    }

    fun cancel() {
        endTalk()
        clear()
    }

    private fun clear() {
        letGo()
        id = ""
        stage = null
        file.delete()
    }

    /** What was said, or why it is not known. */
    fun written(id: String?, text: String?, why: String?, send: () -> Unit) {
        if (id != this.id || stage != Stage.Writing) return
        if (text == null) {
            stage = Stage.Failed
            problem = why ?: "It could not be written down"
            store.feel(Feel.No)
            return
        }
        val goes = sends && sid == store.open
        val elsewhere = sid.takeIf { it != store.open }
        clear()
        if (elsewhere != null) {
            // Another chat has the message box now.
            store.prefs.keepDraft(elsewhere, joined(store.prefs.draft(elsewhere), text))
            store.toast = "What you said waits in its chat"
            return
        }
        draft.put(joined(draft.text, text))
        if (goes) send()
    }

    /** What was asked of the computer is lost with the connection. What was said is not. */
    fun interrupted() {
        if (stage != Stage.Writing) return
        stage = Stage.Failed
        problem = "Your computer went away. What you said is still here"
    }
}

/** What was there, and what was said after it. */
private fun joined(before: String, said: String) = if (before.isBlank()) said else "${before.trimEnd()} $said"

/** Loudness as the ear takes it: a whisper can still be seen. */
private fun shown(loudest: Float) = ((20 * log10(loudest.coerceAtLeast(1e-5f)) + 48) / 42).coerceIn(0f, 1f)

private val ofPhone = Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH)
    .putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)

/** What the microphone does when it is pressed. */
@Composable
fun rememberDictation(store: Store, nav: Navigator): () -> Unit {
    val context = LocalContext.current
    val focus = LocalFocusManager.current
    val typed = rememberLauncherForActivityResult(ActivityResultContracts.StartActivityForResult()) { result ->
        val heard = result.data?.getStringArrayListExtra(RecognizerIntent.EXTRA_RESULTS)?.firstOrNull()
        heard?.let { draft.put(joined(draft.text, it)) }
    }
    val asking = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { given ->
        if (!given) store.voice.wantsTalk = false
        if (given) store.voice.listen() else store.toast = "Allow the microphone for Tive in your phone's settings"
    }
    val start = remember(store, nav) {
        val byPhone = {
            try {
                typed.launch(ofPhone)
            } catch (_: ActivityNotFoundException) {
                store.prefs.ownDictation = false
                nav.sheet = Sheet.Dictation
            }
        }
        {
            val speech = store.speech
            // Only what the computer writes down can be had without hands.
            val cannotTalk = store.voice.wantsTalk && (store.prefs.ownDictation || speech != null && (store.prefs.ownModel ?: speech.model) == null)
            if (cannotTalk || !store.connected) store.voice.wantsTalk = false
            when {
                cannotTalk && store.connected -> {
                    store.toast = "Talking takes something on your computer that listens. Choose it here"
                    nav.sheet = Sheet.Dictation
                }
                store.voice.stage != null || store.voice.talks != null -> {}
                store.prefs.ownDictation -> byPhone()
                !store.connected -> store.toast = "Your computer writes down what you say, and cannot be reached"
                // It says so in a moment, and then this goes on.
                speech == null -> { store.voice.isWanted = true; store.request("speech") }
                // An older bridge leaves it to the user to choose from what is ready.
                (store.prefs.ownModel ?: speech.model) == null && speech.models.any { it.state == "ready" } -> nav.sheet = Sheet.Dictation
                // Nothing on the computer can listen.
                (store.prefs.ownModel ?: speech.model) == null -> {
                    store.prefs.ownDictation = true
                    store.toast = "Dictating with your phone's own, in one language at a time. There are better ones in Settings"
                    byPhone()
                }
                else -> {
                    focus.clearFocus()
                    speech.news?.takeIf { store.prefs.ownModel == null }?.let {
                        store.toast = it
                        store.request("speech_set", "told" to JsonPrimitive(speech.model))
                    }
                    val given = ContextCompat.checkSelfPermission(context, Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED
                    if (given) store.voice.listen() else asking.launch(Manifest.permission.RECORD_AUDIO)
                }
            }
        }
    }
    LaunchedEffect(store.speech) {
        if (store.speech != null && store.voice.isWanted) {
            store.voice.isWanted = false
            start()
        }
    }
    LaunchedEffect(store.voice.wantsTalk) { if (store.voice.wantsTalk) start() }
    return start
}

/** In the place of the message box while someone speaks, and until it is written down. */
@Composable
fun VoiceBar(store: Store, nav: Navigator) {
    val voice = store.voice
    val view = LocalView.current
    BackHandler { voice.cancel() }
    // Whoever speaks does not touch the screen.
    DisposableEffect(Unit) {
        view.keepScreenOn = true
        onDispose { view.keepScreenOn = false }
    }
    Row(Modifier.fillMaxWidth().height(56.dp).padding(horizontal = 7.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
        RoundButton("close", "Throw it away", size = 42.dp, glyph = 18.dp) { voice.cancel() }
        when (voice.stage) {
            Voice.Stage.Listening -> {
                Wave(voice, Modifier.weight(1f))
                var now by remember { mutableLongStateOf(SystemClock.elapsedRealtime()) }
                LaunchedEffect(Unit) { while (true) { delay(200); now = SystemClock.elapsedRealtime() } }
                val seconds = ((now - voice.since) / 1000).coerceAtLeast(0)
                Txt("${seconds / 60}:${(seconds % 60).toString().padStart(2, '0')}", Modifier.widthIn(min = 32.dp), size = 14.sp, color = colors.muted)
                Box(
                    Modifier.size(40.dp).tap(label = "Stop, and put it in the message", shrink = 0.9f) { voice.finish(false) }.lit(Lit.Quiet, CircleShape),
                    Alignment.Center,
                ) { Box(Modifier.size(13.dp).background(colors.text, RoundedCornerShape(3.dp))) }
                Box(Modifier.size(40.dp).tap(label = "Send it as it is", shrink = 0.9f) { voice.finish(true) }.bead(), Alignment.Center) {
                    Icon("send", size = 20.dp, color = androidx.compose.ui.graphics.Color.White)
                }
            }
            Voice.Stage.Writing -> {
                Wave(voice, Modifier.weight(1f))
                val doing = if (voice.sends) "Sending…" else "Writing…"
                Txt(doing, Modifier.padding(end = 12.dp).semantics { liveRegion = LiveRegionMode.Polite }, size = 14.sp, color = colors.muted)
            }
            Voice.Stage.Failed -> {
                Txt(voice.problem, Modifier.weight(1f).semantics { liveRegion = LiveRegionMode.Polite }, size = 14.sp, lines = 2)
                RoundButton("settings", "Dictation settings", size = 40.dp, glyph = 18.dp) { nav.sheet = Sheet.Dictation }
                Pill("Try again", height = 38.dp) { voice.writeDown() }
            }
            // The agent has the word.
            null -> {
                Working()
                Txt(voice.talks.orEmpty(), Modifier.weight(1f).semantics { liveRegion = LiveRegionMode.Polite }, size = 14.sp, color = colors.muted)
                RoundButton("mic", "Say something now", size = 40.dp, glyph = 19.dp) { voice.talkNow() }
            }
        }
    }
}

/** Bars that move to the left as time goes by, the latest at the right. While it is written down, a light runs through them. */
@Composable
private fun Wave(voice: Voice, modifier: Modifier) {
    val color = colors.text
    val isWriting = voice.stage == Voice.Stage.Writing
    // How far the next bar has come, and how long it has been written down.
    var along by remember { mutableFloatStateOf(0f) }
    var light by remember { mutableFloatStateOf(0f) }
    LaunchedEffect(isWriting) {
        var count = voice.levels.size
        var last = withFrameNanos { it }
        val start = last
        while (true) {
            withFrameNanos { now ->
                if (voice.levels.size != count) {
                    count = voice.levels.size
                    last = now
                }
                along = if (isWriting) 0f else ((now - last) / 1e6f / BEAT).coerceAtMost(1f)
                light = (now - start) / 1e9f
            }
        }
    }
    Canvas(modifier.height(28.dp).semantics { contentDescription = if (isWriting) "Being written down" else "Listening" }) {
        val (bar, step) = 3.dp.toPx() to 5.5.dp.toPx()
        val levels = voice.levels
        var ix = 0
        while (true) {
            val left = size.width - bar - (ix + along) * step
            if (left < 0) break
            val level = levels.getOrElse(levels.size - 1 - ix) { 0f }
            val grown = if (ix == 0 && !isWriting) level * along.coerceAtLeast(0.35f) else level
            val high = bar + (size.height - bar) * grown
            val place = left / size.width
            val shine = when {
                isWriting -> {
                    val at = (light * 0.7f) % 1f * 1.6f - 0.3f
                    0.28f + 0.62f * (1 - ((place - at) / 0.22f).let { it * it }).coerceAtLeast(0f)
                }
                level == 0f -> 0.3f
                else -> 0.92f
            }
            // Fades out where it leaves.
            drawRoundRect(color, Offset(left, (size.height - high) / 2), Size(bar, high), CornerRadius(bar / 2), alpha = shine * (place * 5).coerceAtMost(1f))
            ix++
        }
    }
}

private fun weight(bytes: Long) = if (bytes < 1_000_000_000) "${bytes / 1_000_000} MB" else "%.1f GB".format(bytes / 1e9)

/** What listens, chosen once for this computer and every device that is connected to it. */
@Composable
fun DictationSheet(store: Store) {
    val context = LocalContext.current
    val speech = store.speech
    var key by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(store.connected) { if (store.connected) store.request("speech") }
    Column(Modifier.verticalScroll(rememberScrollState()).padding(horizontal = 8.dp)) {
        Txt("Dictation", Modifier.padding(horizontal = 14.dp, vertical = 2.dp).semantics { heading() }, size = 20.sp, weight = FontWeight.SemiBold)
        Txt(
            "What turns your words into text, in any language. Your computer does it, so this counts for all your devices.",
            Modifier.padding(start = 14.dp, end = 14.dp, top = 4.dp, bottom = 10.dp), size = 14.sp, color = colors.muted,
        )
        val ofPhone = store.prefs.ownDictation
        val used = store.prefs.ownModel ?: speech?.model
        val choose = { id: String ->
            store.prefs.ownDictation = false
            store.feel(Feel.Step)
            if (store.prefs.ownModel != null) store.prefs.ownModel = id else store.request("speech_set", "model" to JsonPrimitive(id))
        }
        if (speech == null) Row(Modifier.padding(14.dp)) { if (store.connected) Working() else Txt("Your computer cannot be reached", color = colors.muted) }
        speech?.models?.forEach { model ->
            val chosen = !ofPhone && used == model.id
            val about = JsonPrimitive(model.id)
            Model(
                model.name, "${model.place}. ${model.detail}" + if (model.state == "loading") ". ${weight(model.done)} of ${weight(model.size)}" else if (model.state == "absent") ". ${weight(model.size)}" else "", chosen, model.recommended,
                share = if (model.state == "loading") model.done.toFloat() / model.size.coerceAtLeast(1) else null,
                onTap = if (model.state == "ready") ({ choose(model.id) }) else null,
            ) {
                when (model.state) {
                    "key" -> Pill("Add key", height = 38.dp) { key = "" }
                    "absent" -> Pill("Download", height = 38.dp) {
                        // Whoever gets one wants to use it.
                        store.prefs.ownDictation = false
                        store.request("speech_download", "model" to about)
                    }
                    "loading" -> Pill("Cancel", height = 38.dp) { store.request("speech_stop", "model" to about) }
                    else -> if (chosen) Icon("check", size = 20.dp, color = colors.accent)
                }
            }
            if (model.id == "gemini" && key != null) Column(Modifier.padding(horizontal = 14.dp, vertical = 6.dp), Arrangement.spacedBy(10.dp)) {
                Field(key.orEmpty(), "Your key for the Gemini API", keys = KeyboardOptions(KeyboardCapitalization.None, autoCorrectEnabled = false)) { key = it }
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Pill("Get a free key", height = 40.dp) {
                        runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, "https://aistudio.google.com/apikey".toUri())) }
                    }
                    Pill("Save", primary = true, enabled = !key.isNullOrBlank(), height = 40.dp) {
                        store.toast = "Asking Google whether the key works…"
                        store.prefs.ownDictation = false
                        store.request("speech_set", "key" to JsonPrimitive(key.orEmpty().trim()), "model" to JsonPrimitive("gemini"))
                        key = null
                    }
                }
                Txt("It is kept on your computer, readable only by you.", size = 13.sp, color = colors.faint)
            }
        }
        if (remember { ofPhone(context) }) Model("This phone's own", "One language at a time, the one of your phone", ofPhone, onTap = { store.prefs.ownDictation = true; store.feel(Feel.Step) }) {
            if (ofPhone) Icon("check", size = 20.dp, color = colors.accent)
        }
        if (!ofPhone && used != null) Row(Modifier.padding(horizontal = 14.dp, vertical = 8.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Txt("Only for this phone", size = 16.sp)
                Txt("Your other devices keep the one they have", size = 13.5.sp, color = colors.muted)
            }
            Toggle(store.prefs.ownModel != null, "Only for this phone") { store.prefs.ownModel = if (it) used else null }
        }
        if (!ofPhone && speech != null && used == "gemini") Row(Modifier.padding(horizontal = 14.dp, vertical = 8.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Txt("Tidy up what I say", size = 16.sp)
                Txt("Leaves out “um” and what you take back. But it also follows what sounds like an order to it, such as “make that shorter”", size = 13.5.sp, color = colors.muted)
            }
            Toggle(speech.tidy, "Tidy up what I say") { store.request("speech_set", "tidy" to JsonPrimitive(it)) }
        }
        if (!ofPhone && speech != null) {
            var words by remember(speech.words) { mutableStateOf(speech.words.joinToString(", ")) }
            val typed = words != speech.words.joinToString(", ")
            Column(Modifier.padding(horizontal = 14.dp, vertical = 8.dp), Arrangement.spacedBy(8.dp)) {
                Txt("Your own words", size = 16.sp)
                Txt("Names and terms that are to be spelled right, with commas between them. They go along with what you say", size = 13.5.sp, color = colors.muted)
                Field(words, "Kubernetes, Zoë") { words = it }
                if (typed) Pill("Save", primary = true, height = 36.dp) { store.request("speech_set", "words" to JsonPrimitive(words)) }
            }
        }
        val goes = when {
            ofPhone -> "Your phone decides where this is turned into text."
            used == "gemini" -> "What you say goes to Google, which Tive tells not to keep it. With a free key, Google may still use it to improve its products. Names of files in your project go along, so that they are spelled right."
            used == "openrouter" -> "What you say goes to Google by way of OpenRouter, and is paid from your balance there. Names of files in your project go along, so that they are spelled right."
            used != null -> "What you say stays between this phone and your computer."
            else -> ""
        }
        if (goes.isNotEmpty()) Txt(goes, Modifier.padding(horizontal = 14.dp, vertical = 10.dp), size = 13.sp, color = colors.faint)
    }
}

private fun ofPhone(context: Context) = ofPhone.resolveActivity(context.packageManager) != null

@Composable
private fun Model(
    name: String, detail: String, chosen: Boolean, recommended: Boolean = false, share: Float? = null, onTap: (() -> Unit)?, end: @Composable () -> Unit,
) = Row(
    Modifier.fillMaxWidth().then(if (onTap != null) Modifier.press(RoundedCornerShape(16.dp), onTap = onTap) else Modifier)
        .heightIn(min = 60.dp).padding(horizontal = 14.dp, vertical = 9.dp),
    Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
) {
    Column(Modifier.weight(1f)) {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            Txt(name, size = 16.sp, weight = if (chosen) FontWeight.Medium else FontWeight.Normal, lines = 1)
            if (recommended) Txt(
                "Recommended", Modifier.background(colors.accent.copy(alpha = 0.18f), RoundedCornerShape(6.dp)).padding(horizontal = 7.dp, vertical = 2.dp),
                size = 12.sp, color = colors.accent,
            )
        }
        Txt(detail, size = 13.5.sp, color = colors.muted)
        if (share != null) Box(Modifier.padding(top = 7.dp).fillMaxWidth().height(3.dp).background(colors.hairline, CircleShape)) {
            Box(Modifier.fillMaxWidth(share.coerceIn(0f, 1f)).height(3.dp).background(colors.accent, CircleShape))
        }
    }
    end()
}
