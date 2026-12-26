package app.tive

import android.os.Build
import android.os.SystemClock
import android.util.Log
import android.view.HapticFeedbackConstants as Buzz
import android.view.View

/** A light tick for whatever is tapped, unless what it did is felt already. */
object Touch {
    var last = 0L

    fun tapped(view: View) {
        if (SystemClock.uptimeMillis() - last > 80) view.performHapticFeedback(Buzz.CONTEXT_CLICK)
    }

    fun switched(view: View, on: Boolean) {
        last = SystemClock.uptimeMillis()
        val new = if (on) Buzz.TOGGLE_ON else Buzz.TOGGLE_OFF
        view.performHapticFeedback(if (Build.VERSION.SDK_INT >= 34) new else Buzz.KEYBOARD_TAP)
    }
}

/** What can be felt because it means something, and so more than a tap. */
enum class Feel { Sent, Done, Asked, Yes, No, Stopped, Edge, Step }

/** Uses the effects of the phone, which follow its own settings. */
class Feeling {
    /** What is on screen. */
    var view: View? = null

    fun feel(what: Feel) {
        val view = view ?: return
        val now = Build.VERSION.SDK_INT
        Log.d("Tive", "feel $what")
        Touch.last = SystemClock.uptimeMillis()
        when (what) {
            Feel.Sent -> view.buzz(Buzz.KEYBOARD_TAP)
            // Two soft ones, as opposed to the firm ones of a question.
            Feel.Done -> view.buzz(Buzz.CONTEXT_CLICK, Buzz.CONTEXT_CLICK)
            Feel.Asked -> view.buzz(Buzz.LONG_PRESS, Buzz.CONTEXT_CLICK)
            Feel.Yes -> view.buzz(if (now >= 30) Buzz.CONFIRM else Buzz.CONTEXT_CLICK)
            Feel.No -> view.buzz(if (now >= 30) Buzz.REJECT else Buzz.LONG_PRESS)
            Feel.Stopped -> view.buzz(Buzz.LONG_PRESS)
            Feel.Edge -> view.buzz(if (now >= 34) Buzz.GESTURE_THRESHOLD_ACTIVATE else Buzz.CONTEXT_CLICK)
            Feel.Step -> view.buzz(Buzz.CONTEXT_CLICK)
        }
    }

    private fun View.buzz(first: Int, then: Int? = null) {
        performHapticFeedback(first)
        if (then != null) postDelayed({ performHapticFeedback(then) }, 130)
    }
}

private val REFUSALS = Regex("(no|deny|don.?t|do not|reject|decline|cancel|abort|never)\\b.*", RegexOption.IGNORE_CASE)

/** An answer that says no, in the words of whichever agent asked. */
fun refuses(answer: String) = REFUSALS.matches(answer.trim())
