package app.tive

import android.content.Context
import android.os.Handler
import android.os.Looper
import android.speech.tts.TextToSpeech
import android.speech.tts.UtteranceProgressListener
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue

/** Reads out with the voice of this phone. What is read is not sent anywhere by Tive. */
class Aloud(private val context: Context, private val onNoVoice: () -> Unit) {
    /** The message being read, or `talk`. */
    var reads by mutableStateOf<String?>(null)
        private set

    private var voice: TextToSpeech? = null
    private var isReady = false
    private var waits: String? = null
    /** Counts what was begun, so that the end of an earlier one is known as such. */
    private var turn = 0
    private val main = Handler(Looper.getMainLooper())

    fun say(text: String, of: String) {
        stop()
        reads = of
        if (isReady) return speak(text)
        waits = text
        if (voice != null) return
        voice = TextToSpeech(context) { status -> main.post { begun(status == TextToSpeech.SUCCESS) } }
    }

    private fun begun(isGood: Boolean) {
        val text = waits
        waits = null
        isReady = isGood
        if (!isGood) {
            voice?.shutdown()
            voice = null
            reads = null
            return onNoVoice()
        }
        voice?.setOnUtteranceProgressListener(object : UtteranceProgressListener() {
            override fun onStart(id: String) {}
            override fun onDone(id: String) = ended(id)
            @Deprecated("Deprecated in Java")
            override fun onError(id: String) = ended(id)
            override fun onError(id: String, code: Int) = ended(id)
        })
        text?.let(::speak)
    }

    private fun ended(id: String) {
        main.post { if (id == "$turn last") reads = null }
    }

    private fun speak(text: String) {
        turn++
        // It takes only so much at once.
        val most = TextToSpeech.getMaxSpeechInputLength() - 1
        val pieces = text.lines().flatMap { it.chunked(most) }.filter { it.isNotBlank() }
        pieces.forEachIndexed { ix, piece ->
            val id = if (ix == pieces.lastIndex) "$turn last" else "$turn $ix"
            if (voice?.speak(piece, TextToSpeech.QUEUE_ADD, null, id) != TextToSpeech.SUCCESS) return stop()
        }
        if (pieces.isEmpty()) reads = null
    }

    fun stop() {
        turn++
        waits = null
        reads = null
        voice?.stop()
    }
}
