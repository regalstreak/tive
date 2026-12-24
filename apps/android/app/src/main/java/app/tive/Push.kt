package app.tive

import android.content.Context
import com.google.firebase.FirebaseApp
import com.google.firebase.FirebaseOptions
import com.google.firebase.messaging.FirebaseMessaging
import com.google.firebase.messaging.FirebaseMessagingService
import com.google.firebase.messaging.RemoteMessage

/** Being woken by Google, which carries what only this phone can open. */
object Push {
    /** Whether this build knows whom to ask. */
    val isPossible = BuildConfig.FIREBASE_APP.isNotEmpty()

    fun start(context: Context) {
        if (!isPossible || FirebaseApp.getApps(context).isNotEmpty()) return
        val options = FirebaseOptions.Builder().setApplicationId(BuildConfig.FIREBASE_APP)
            .setApiKey(BuildConfig.FIREBASE_KEY).setProjectId(BuildConfig.FIREBASE_PROJECT)
            .setGcmSenderId(BuildConfig.FIREBASE_SENDER).build()
        FirebaseApp.initializeApp(context, options)
    }

    /** Asks for the address of this phone; null without Google's services. */
    fun address(onAnswer: (String?) -> Unit) {
        if (!isPossible) return onAnswer(null)
        runCatching {
            FirebaseMessaging.getInstance().token.addOnCompleteListener { onAnswer(if (it.isSuccessful) it.result else null) }
        }.onFailure { onAnswer(null) }
    }
}

class PushService : FirebaseMessagingService() {
    private val store get() = (application as TiveApp).store

    override fun onNewToken(token: String) = store.onMain { store.registerPush() }

    override fun onMessageReceived(message: RemoteMessage) {
        val sealed = message.data["sealed"] ?: return
        store.onMain { store.pushed(sealed) }
    }
}
