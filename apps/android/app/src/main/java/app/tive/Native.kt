package app.tive

import android.content.Context

/** The core, written in Rust and shared with the Mac app. See `crates/tive-mobile`. */
object Native {
    fun interface Listener {
        /** A JSON array of what changed. Called on any thread. */
        fun onUpdates(updates: String)
    }

    init {
        System.loadLibrary("tive_mobile")
    }

    external fun start(context: Context, folder: String, name: String, listener: Listener)

    external fun call(call: String): String
}
