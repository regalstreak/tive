package app.tive

import android.os.Build
import android.util.Log
import android.view.HapticFeedbackConstants as Buzz
import android.view.View

/** What can be felt. Only what means something: a phone that buzzes at every tap says nothing. */
enum class Feel { Sent, Done, Asked, Yes, No, Stopped, Edge, Step }

/** Uses the effects of the phone, which follow its own settings. */
class Feeling {
    /** What is on screen. */
    var view: View? = null

    fun feel(what: Feel) {
        val view = view ?: return
        val now = Build.VERSION.SDK_INT
        Log.d("Tive", "feel $what")
        when (what) {
            Feel.Sent -> view.buzz(Buzz.KEYBOARD_TAP)
            // Two soft ones, as opposed to the firm ones of a question.
            Feel.Done -> view.buzz(Buzz.CLOCK_TICK, Buzz.CLOCK_TICK)
            Feel.Asked -> view.buzz(Buzz.LONG_PRESS, Buzz.CONTEXT_CLICK)
            Feel.Yes -> view.buzz(if (now >= 30) Buzz.CONFIRM else Buzz.CONTEXT_CLICK)
            Feel.No -> view.buzz(if (now >= 30) Buzz.REJECT else Buzz.LONG_PRESS)
            Feel.Stopped -> view.buzz(Buzz.CONTEXT_CLICK)
            Feel.Edge -> view.buzz(if (now >= 34) Buzz.GESTURE_THRESHOLD_ACTIVATE else Buzz.CLOCK_TICK)
            Feel.Step -> view.buzz(if (now >= 34) Buzz.SEGMENT_TICK else Buzz.CLOCK_TICK)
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
