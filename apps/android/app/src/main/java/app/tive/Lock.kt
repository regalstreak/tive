package app.tive

import android.app.KeyguardManager
import android.content.Context
import android.hardware.biometrics.BiometricManager.Authenticators.BIOMETRIC_WEAK
import android.hardware.biometrics.BiometricManager.Authenticators.DEVICE_CREDENTIAL
import android.hardware.biometrics.BiometricPrompt
import android.os.Build
import android.os.CancellationSignal
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/** Without a code on the phone there is nothing to ask for. */
fun canLock(context: Context) = context.getSystemService(KeyguardManager::class.java).isDeviceSecure

fun askWhoItIs(context: Context, onKnown: () -> Unit) {
    val prompt = BiometricPrompt.Builder(context).setTitle("Open Tive")
    when {
        Build.VERSION.SDK_INT >= 30 -> prompt.setAllowedAuthenticators(BIOMETRIC_WEAK or DEVICE_CREDENTIAL)
        Build.VERSION.SDK_INT == 29 -> @Suppress("DEPRECATION") prompt.setDeviceCredentialAllowed(true)
        else -> prompt.setNegativeButton("Cancel", context.mainExecutor) { _, _ -> }
    }
    val answer = object : BiometricPrompt.AuthenticationCallback() {
        override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) = onKnown()
    }
    prompt.build().authenticate(CancellationSignal(), context.mainExecutor, answer)
}

@Composable
fun LockPage(onAsk: () -> Unit) {
    LaunchedEffect(Unit) { onAsk() }
    Column(
        Modifier.fillMaxSize().background(colors.canvas).solid(), Arrangement.Center, Alignment.CenterHorizontally,
    ) {
        Txt("Tive", size = 30.sp, weight = FontWeight.SemiBold)
        Txt("Locked", Modifier.padding(top = 4.dp, bottom = 24.dp), color = colors.muted)
        Pill("Unlock", primary = true, onTap = onAsk)
    }
}
