package app.tive

import kotlinx.serialization.json.JsonPrimitive
import android.Manifest
import android.content.Intent
import android.net.ConnectivityManager
import android.net.Network
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.SystemClock
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalView
import androidx.core.content.IntentCompat

class MainActivity : ComponentActivity() {
    private val store get() = (application as TiveApp).store

    /** Shared from another app, for the next message. */
    private var shared by mutableStateOf<Intent?>(null)
    private val asks = registerForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        // Without permission nothing can be shown, so say so and stop asking the computer to push.
        if (!granted) {
            store.prefs.stay = false
            store.registerPush()
            store.toast = "Allow notifications for Tive in your phone's settings"
        }
    }

    private var locked by mutableStateOf(false)
    private var left = 0L

    /** An opaque sheet over the app while it is off screen, so that no picture of it is kept. */
    private var covered by mutableStateOf(false)

    /**
     * Coming back to a network is the moment to try again, not some seconds later.
     * Off screen that is for nobody, unless the app stays connected to tell.
     */
    private val network = object : ConnectivityManager.NetworkCallback() {
        override fun onAvailable(network: Network) {
            if (store.visible || Keep.runs) store.wake()
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // The new menu looks at the clipboard too late: "Paste" is missing the first time after something was copied.
        @OptIn(androidx.compose.foundation.ExperimentalFoundationApi::class)
        androidx.compose.foundation.ComposeFoundationFlags.isNewContextMenuEnabled = false
        locked = store.prefs.lock && canLock(this)
        hideFromRecents()
        handle(intent)
        getSystemService(ConnectivityManager::class.java).registerDefaultNetworkCallback(network)
        setContent {
            androidx.compose.runtime.CompositionLocalProvider(LocalSavesPower provides store.savesPower) { TiveTheme(store.prefs.appearance) {
                val view = LocalView.current
                SideEffect {
                    store.feeling.view = view
                    // Also for what is held, which the system does by itself.
                    view.isHapticFeedbackEnabled = store.prefs.vibrates
                }
                val dark = colors.dark
                LaunchedEffect(dark) {
                    val clear = android.graphics.Color.TRANSPARENT
                    val style = if (dark) SystemBarStyle.dark(clear) else SystemBarStyle.light(clear, clear)
                    enableEdgeToEdge(style, style)
                }
                // Nothing is behind the lock that could still be typed into.
                if (locked) {
                    LockPage { askWhoItIs(this) { locked = false } }
                } else {
                    Shell(store, shared, { shared = null }, ::askToNotify)
                    Questions(store)
                    if (covered) Box(Modifier.fillMaxSize().background(colors.canvas).solid())
                }
            } }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        handle(intent)
    }

    private fun handle(intent: Intent) {
        when (intent.action) {
            // From any website or app, and so only a question.
            Intent.ACTION_VIEW -> intent.dataString?.let { link -> store.askToPair(link)?.let { store.toast = it } }
            Intent.ACTION_SEND, Intent.ACTION_SEND_MULTIPLE -> shared = intent
            "app.tive.AGENTS" -> store.wantsAgents = true
            else -> intent.getStringExtra("sid")?.let {
                store.open(it, intent.getStringExtra("computer"))
                store.called++
            }
        }
        // Turning the phone must not do it again.
        setIntent(Intent())
    }

    private fun askToNotify() {
        if (Build.VERSION.SDK_INT >= 33) asks.launch(Manifest.permission.POST_NOTIFICATIONS)
    }

    /** The app switcher's picture of the app would show the chat, the files and the terminal. */
    private fun hideFromRecents() {
        if (Build.VERSION.SDK_INT >= 33) setRecentsScreenshotEnabled(!(store.prefs.lock && canLock(this)))
    }

    override fun onPause() {
        super.onPause()
        if (store.prefs.lock && canLock(this)) covered = true
        hideFromRecents()
    }

    /** Back on screen, the cover is of no use (a dialog that paused the app included). */
    override fun onResume() {
        super.onResume()
        covered = false
    }

    override fun onStart() {
        super.onStart()
        // A look at another app does not lock it.
        val away = SystemClock.elapsedRealtime() - left
        if (left > 0 && away > 60_000 && store.prefs.lock && canLock(this)) locked = true
        store.visible = true
        store.wake()
        store.openFirst()
        store.open?.let { sid ->
            store.unseen.remove(sid)
            if (store.sessions.any { it.sid == sid && it.unread }) {
                store.request("mark", "sid" to JsonPrimitive(sid), "unread" to JsonPrimitive(false))
            }
        }
        Keep.stop(this)
    }

    override fun onStop() {
        super.onStop()
        store.count()
        store.visible = false
        store.voice.leave()
        left = SystemClock.elapsedRealtime()
        store.keep()
        // What waits for an answer there is worth a notification.
        store.away()
        if (store.keeps) Keep.start(this)
    }

    override fun onDestroy() {
        super.onDestroy()
        // Or it would keep all of this.
        if (store.feeling.view?.context === this) store.feeling.view = null
        getSystemService(ConnectivityManager::class.java).unregisterNetworkCallback(network)
    }
}

/** The files in a share. */
fun Intent.files(): List<Uri> =
    if (action == Intent.ACTION_SEND_MULTIPLE) IntentCompat.getParcelableArrayListExtra(this, Intent.EXTRA_STREAM, Uri::class.java).orEmpty()
    else listOfNotNull(IntentCompat.getParcelableExtra(this, Intent.EXTRA_STREAM, Uri::class.java))
