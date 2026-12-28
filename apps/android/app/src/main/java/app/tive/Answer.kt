package app.tive

import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import androidx.core.content.ContextCompat
import kotlinx.serialization.Serializable

/** What a notification is answered with, before the app is open at all. */
@Serializable
data class Said(
    val sid: String = "",
    /** The question that was asked, so that one that is closed is not answered. */
    val dialog: String? = null,
    /** One of its answers, tapped. */
    val value: String? = null,
    /** What was typed, which is the next message when nothing is asked. */
    val text: String? = null,
    val title: String = "",
    val computer: String? = null,
)

/** An answer is on its way; null when it got through, or why it did not. */
class Returned(val why: String?)

/** The tap on a notification: no app on screen, so the work has a place of its own. */
class AnswerGave : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val said = Answering.said(intent) ?: return
        // The system keeps the phone awake while this runs, which a receiver
        // alone would not be for long enough to reach the computer.
        if (Answering.start(context, said)) return
        val pending = goAsync()
        Thread {
            Answering.found(context, said, Answering.send(context, said))
            pending.finish()
        }.start()
    }
}

/** Sends one answer and says how it went, then leaves. */
class AnswerService : Service() {
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val said = Answering.said(intent) ?: return START_NOT_STICKY
        val notices = (application as TiveApp).store.notices
        val notice = notices.sending(said)
        runCatching {
            when {
                Build.VERSION.SDK_INT >= 34 -> startForeground(SAYING, notice, ServiceInfo.FOREGROUND_SERVICE_TYPE_SHORT_SERVICE)
                else -> startForeground(SAYING, notice)
            }
        }.onFailure { stopSelf() }
        Thread {
            Answering.found(this, said, Answering.send(this, said))
            stopSelf()
        }.start()
        return START_NOT_STICKY
    }

    companion object {
        /** Not the chat's own, which says what happened. */
        const val SAYING = 0x7e57
    }
}

object Answering {
    /** Every tap carries its own, so two of them do not stand in for each other. */
    fun asked(intent: Intent?): Said? = intent?.let { asked ->
        runCatching { json.decodeFromString<Said>(asked.getStringExtra("said").orEmpty()) }.getOrNull()
    }?.takeIf { it.sid.isNotEmpty() }

    fun said(intent: Intent?): Said? {
        val given = asked(intent) ?: return null
        android.util.Log.i("Tive", "answer asked ${given.sid.take(8)} ${given.value} ${given.dialog?.take(8)}")
        val typed = intent?.let { android.app.RemoteInput.getResultsFromIntent(it) }?.getCharSequence(KEY)
        return given.copy(text = typed?.toString()?.takeIf { it.isNotBlank() } ?: given.text)
    }

    /** A tap made from outside the app: the system says when we must not. */
    fun start(context: Context, said: Said): Boolean = runCatching {
        ContextCompat.startForegroundService(context, intent(context, said))
    }.isSuccess

    fun intent(context: Context, said: Said): Intent =
        Intent(context, AnswerService::class.java).putExtra("said", json.encodeToString(Said.serializer(), said))

    /** The answer itself: a connection of its own, before any chat is on screen. */
    fun send(context: Context, said: Said): Returned {
        val store = (context.applicationContext as TiveApp).store
        return Returned(store.answerOnNotice(said))
    }

    /** Says in the notification what the computer answered. */
    fun found(context: Context, said: Said, returned: Returned) {
        (context.applicationContext as TiveApp).store.notices
            .answered(said, returned.why)
        // The chat that was answered is no longer waiting for it.
        (context.applicationContext as TiveApp).store.forgetAsked(said.sid)
    }

    const val KEY = "text"
}
