package app.tive

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import androidx.core.content.ContextCompat

private const val DONE = "done"
private const val STAY = "stay"

/** Says when an agent is done or waits. */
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

    /** `locked` if Tive asks who it is, which nobody could tell from what is said here. */
    fun finished(sid: String, title: String, text: String, locked: Boolean, computer: String? = null) {
        fun saying(title: String, text: String) = Notification.Builder(context, DONE)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(title)
            .setContentText(text)
            .setStyle(Notification.BigTextStyle().bigText(text))
            .setContentIntent(opening(sid, computer))
            .setAutoCancel(true)
        // For a lock screen that is to hide what is private.
        val neutral = saying("Tive", "An agent is done or needs you").build()
        val full = saying(title, text).setVisibility(Notification.VISIBILITY_PRIVATE).setPublicVersion(neutral).build()
        val notice = if (locked) neutral else full
        // Without the permission this does nothing, which is what was asked for.
        manager.notify(sid.hashCode(), notice)
    }

    fun clearAll() = manager.cancelAll()

    fun clear(sid: String) = manager.cancel(sid.hashCode())

    fun staying(): Notification = Notification.Builder(context, STAY)
        .setSmallIcon(R.drawable.ic_notification)
        .setContentTitle("Connected to your computer")
        .setContentIntent(opening(null))
        .setOngoing(true)
        .build()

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
