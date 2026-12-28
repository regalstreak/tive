package app.tive

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.RemoteInput
import android.content.Context
import android.content.Intent
import android.graphics.drawable.Icon
import android.app.Service
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import androidx.core.content.ContextCompat

private const val DONE = "done"
private const val STAY = "stay"

/** Says when an agent is done or waits, and takes the answer where it is. */
class Notices(private val context: Context) {
    private val manager = context.getSystemService(NotificationManager::class.java)

    init {
        manager.createNotificationChannel(
            NotificationChannel(DONE, "Agents", NotificationManager.IMPORTANCE_DEFAULT)
                .apply { description = "When an agent finishes or needs you" },
        )
        manager.createNotificationChannel(
            NotificationChannel(STAY, "Staying connected", NotificationManager.IMPORTANCE_MIN).apply { setShowBadge(false) },
        )
    }

    /**
     * `locked` if Tive asks who it is: then nothing but what is tapped after the
     * phone is unlocked may be done with it.
     */
    fun finished(sid: String, title: String, text: String, locked: Boolean, computer: String? = null, dialog: Dialog? = null) {
        // For a lock screen that is to hide what is private.
        val neutral = saying(sid, "Tive", "An agent is done or needs you", computer, null, locked = false).build()
        val full = saying(sid, title, text, computer, dialog, locked).setVisibility(Notification.VISIBILITY_PRIVATE)
            .setPublicVersion(neutral).build()
        val notice = if (locked) neutral else full
        // Without the permission this does nothing, which is what was asked for.
        manager.notify(sid.hashCode(), notice)
    }

    /** The answer on its way, quiet, so that it is known to be being sent. */
    fun sending(said: Said): Notification = Notification.Builder(context, STAY)
        .setSmallIcon(R.drawable.ic_notification)
        .setContentTitle(said.title.ifEmpty { "Tive" })
        .setContentText(if (said.text != null && said.value == null) "Sending your message…" else "Sending your answer…")
        .setOngoing(true)
        .build()

    /** What came of it: `why` when it did not get through. */
    fun answered(said: Said, why: String?) {
        val title = said.title.ifEmpty { "Tive" }
        val told = when {
            why == null && said.value != null -> said.value.orEmpty()
            why == null -> "Sent"
            why == "unreachable" -> "Your computer could not be reached"
            // Another device answered it, or the chat went on.
            else -> "Not sent: $why"
        }
        val notice = Notification.Builder(context, DONE)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(title)
            .setContentText(told)
            .setContentIntent(opening(said.sid, said.computer))
            .setAutoCancel(true)
            .setOnlyAlertOnce(true)
            // Only a computer that was not there is worth asking again.
            .apply { if (why == "unreachable") addAction(tryAgain(said)) }
            .build()
        manager.notify(said.sid.hashCode(), notice)
        // Nobody should be asked to answer it again.
        manager.cancel(AnswerService.SAYING)
    }

    fun clearAll() = manager.cancelAll()

    fun clear(sid: String) = manager.cancel(sid.hashCode())

    fun staying(): Notification = Notification.Builder(context, STAY)
        .setSmallIcon(R.drawable.ic_notification)
        .setContentTitle("Connected to your computer")
        .setContentIntent(opening(null))
        .setOngoing(true)
        .build()

    /** The chat, its answers, and a field for what comes next. */
    private fun saying(
        sid: String,
        title: String,
        text: String,
        computer: String?,
        dialog: Dialog?,
        locked: Boolean,
    ): Notification.Builder {
        val builder = Notification.Builder(context, DONE)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(title)
            .setContentText(text)
            .setStyle(Notification.BigTextStyle().bigText(text))
            .setContentIntent(opening(sid, computer))
            // A push and a connection can tell the same thing.
            .setOnlyAlertOnce(true)
        val options = dialog?.options.orEmpty().take(3)
        for (option in options) builder.addAction(answer(sid, title, computer, dialog!!.id, option, locked))
        // Words, for a question that wants them, and for what comes next.
        if (options.size < 3) builder.addAction(reply(sid, title, computer, if (dialog == null) text else "", locked))
        return builder
    }

    /** One answer of a question, sent as it was tapped. */
    private fun answer(
        sid: String,
        title: String,
        computer: String?,
        dialog: String,
        option: String,
        locked: Boolean,
    ): Notification.Action {
        val said = Said(sid = sid, dialog = dialog, value = option, title = title, computer = computer)
        val open = Intent(context, AnswerGave::class.java).putExtra("said", json.encodeToString(Said.serializer(), said))
        val intent = PendingIntent.getBroadcast(
            context, said.hashCode(), open, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        return Notification.Action.Builder(icon(), option, intent).onlyIfUnlocked(locked)
    }

    /** A field in the notification, for what is typed there. */
    private fun reply(sid: String, title: String, computer: String?, about: String, locked: Boolean): Notification.Action {
        val said = Said(sid = sid, title = title, computer = computer)
        val open = Intent(context, AnswerGave::class.java).putExtra("said", json.encodeToString(Said.serializer(), said))
        // What is typed is put into this one, which only our own receiver gets.
        val intent = PendingIntent.getBroadcast(
            context, said.hashCode() + 7, open, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_MUTABLE,
        )
        val field = RemoteInput.Builder(Answering.KEY).setLabel(if (about.isEmpty()) "Reply" else "Say something").build()
        return Notification.Action.Builder(icon(), "Reply", intent)
            .addRemoteInput(field)
            .setAllowGeneratedReplies(true)
            .onlyIfUnlocked(locked)
    }

    /** The same answer once more, when the computer could not be reached. */
    private fun tryAgain(said: Said): Notification.Action {
        val open = Intent(context, AnswerGave::class.java).putExtra("said", json.encodeToString(Said.serializer(), said))
        val intent = PendingIntent.getBroadcast(
            context, said.hashCode() + 13, open, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        return Notification.Action.Builder(icon(), "Try again", intent).build()
    }

    private fun icon(): Icon = Icon.createWithResource(context, R.drawable.ic_notification)

    /** With Tive locked, nothing is answered before the phone is unlocked. */
    private fun Notification.Action.Builder.onlyIfUnlocked(locked: Boolean): Notification.Action {
        if (locked && Build.VERSION.SDK_INT >= 36) setAuthenticationRequired(true)
        return build()
    }

    private fun opening(sid: String?, computer: String? = null): PendingIntent {
        val open = Intent(context, MainActivity::class.java).putExtra("sid", sid).putExtra("computer", computer)
        val flags = PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        return PendingIntent.getActivity(context, sid.hashCode(), open, flags)
    }
}

/** Keeps the connection while the app is in the background, for whoever turned that on. */
class Keep : Service() {
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val notice = (application as TiveApp).store.notices.staying()
        if (Build.VERSION.SDK_INT >= 34) {
            startForeground(1, notice, ServiceInfo.FOREGROUND_SERVICE_TYPE_REMOTE_MESSAGING)
        } else {
            startForeground(1, notice)
        }
        return START_STICKY
    }

    companion object {
        fun start(context: Context) {
            // Refused when the system thinks the app is not in front any more.
            runCatching { ContextCompat.startForegroundService(context, Intent(context, Keep::class.java)) }
        }

        fun stop(context: Context) {
            context.stopService(Intent(context, Keep::class.java))
        }
    }
}
