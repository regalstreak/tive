package app.tive

import android.app.PendingIntent
import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.os.Build
import android.text.format.DateFormat
import android.view.View
import android.widget.RemoteViews
import androidx.core.content.edit
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import java.util.Date
import kotlin.concurrent.thread

/** How many agents of a computer need the user and work, and when that was so. */
@Serializable
data class Count(val needs: Int, val works: Int, val at: Long)

/** The widget on the home screen: who needs the user, who works, and how old that is. */
class Widget : AppWidgetProvider() {
    override fun onUpdate(context: Context, manager: AppWidgetManager, ids: IntArray) {
        draw(context)
        Refresh.often(context)
        Refresh.soon(context)
    }

    override fun onDisabled(context: Context) = Refresh.never(context)

    companion object {
        private const val KEPT = "counts"

        private fun stored(context: Context) = context.getSharedPreferences("widget", Context.MODE_PRIVATE)

        private fun ids(context: Context) = AppWidgetManager.getInstance(context)?.getAppWidgetIds(ComponentName(context, Widget::class.java)) ?: IntArray(0)

        fun isThere(context: Context) = ids(context).isNotEmpty()

        private fun counts(context: Context): Map<String, Count> =
            runCatching { Json.decodeFromString<Map<String, Count>>(stored(context).getString(KEPT, null)!!) }.getOrDefault(emptyMap())

        /** What is known now, by computer. Those that were not reached keep what they had, with its time. */
        fun keep(context: Context, known: Map<String, Count>, computers: List<Computer>) {
            val names = computers.associate { it.id to it.name }
            val next = (counts(context) + known).filterKeys { it in names }
            stored(context).edit {
                putString(KEPT, Json.encodeToString(next))
                putString("names", Json.encodeToString(names))
            }
            draw(context)
        }

        private fun draw(context: Context) {
            val names = runCatching { Json.decodeFromString<Map<String, String>>(stored(context).getString("names", null)!!) }.getOrDefault(emptyMap())
            val counts = counts(context)
            val needs = counts.values.sumOf { it.needs }
            val works = counts.values.sumOf { it.works }
            val views = RemoteViews(context.packageName, R.layout.widget)
            val isKnown = counts.isNotEmpty()
            views.setViewVisibility(R.id.counts, if (isKnown) View.VISIBLE else View.GONE)
            views.setTextViewText(R.id.needs, "$needs")
            views.setTextViewText(R.id.needs_word, if (needs == 1) "needs you" else "need you")
            views.color(context, R.id.needs, if (needs > 0) R.color.widget_needs else R.color.widget_faint)
            views.setTextViewText(R.id.works, "$works")
            views.color(context, R.id.works, if (works > 0) R.color.widget_works else R.color.widget_faint)
            views.setTextViewText(R.id.at, if (isKnown) age(context, counts, names) else "Open Tive to see your agents here")
            val open = Intent(context, MainActivity::class.java).setAction("app.tive.AGENTS").addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            val flags = PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
            views.setOnClickPendingIntent(R.id.widget, PendingIntent.getActivity(context, 0, open, flags))
            AppWidgetManager.getInstance(context)?.updateAppWidget(ids(context), views)
        }

        /** By its name, where that is possible, so that it changes with the look of the system. */
        private fun RemoteViews.color(context: Context, view: Int, color: Int) =
            if (Build.VERSION.SDK_INT >= 31) setColor(view, "setTextColor", color) else setTextColor(view, context.getColor(color))

        /** When it was so; and if one computer was not reached for longer than the others, which. */
        private fun age(context: Context, counts: Map<String, Count>, names: Map<String, String>): String {
            val latest = counts.values.maxOf { it.at }
            val (id, oldest) = counts.minBy { it.value.at }
            return if (latest - oldest.at < 45 * 60_000) "At ${time(context, latest)}" else "${names[id] ?: "One"} not reached since ${time(context, oldest.at)}"
        }

        private fun time(context: Context, at: Long): String {
            val clock = DateFormat.getTimeFormat(context).format(Date(at))
            if (android.text.format.DateUtils.isToday(at)) return clock
            return DateFormat.format(DateFormat.getBestDateTimePattern(context.resources.configuration.locales[0], "MMMd"), at).toString() + ", " + clock
        }
    }
}

/**
 * Asks the computers now and then while the app is not open. The system chooses
 * when, so that a phone which sleeps is not woken for it.
 */
class Refresh : JobService() {
    override fun onStartJob(job: JobParameters): Boolean {
        val store = (application as TiveApp).store
        if (!Widget.isThere(this)) return false
        thread(name = "widget") {
            val counts = store.glance()
            store.onMain {
                if (counts != null) store.counted(counts)
                jobFinished(job, false)
            }
        }
        return true
    }

    override fun onStopJob(job: JobParameters) = false

    companion object {
        private const val OFTEN = 1
        private const val SOON = 2

        private fun jobs(context: Context) = context.getSystemService(JobScheduler::class.java)

        private fun job(context: Context, id: Int) =
            JobInfo.Builder(id, ComponentName(context, Refresh::class.java)).setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY)

        fun often(context: Context) {
            if (jobs(context).getPendingJob(OFTEN) == null) jobs(context).schedule(job(context, OFTEN).setPeriodic(30 * 60_000L).build())
        }

        fun soon(context: Context) {
            if (Widget.isThere(context)) jobs(context).schedule(job(context, SOON).build())
        }

        fun never(context: Context) = listOf(OFTEN, SOON).forEach { jobs(context).cancel(it) }
    }
}
