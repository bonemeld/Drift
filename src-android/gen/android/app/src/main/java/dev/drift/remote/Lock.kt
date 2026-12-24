package dev.drift.remote

import android.content.Context
import android.os.Build
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.widget.Button
import android.widget.FrameLayout
import androidx.appcompat.app.AppCompatActivity
import androidx.biometric.BiometricManager
import androidx.biometric.BiometricManager.Authenticators.BIOMETRIC_WEAK
import androidx.biometric.BiometricManager.Authenticators.DEVICE_CREDENTIAL
import androidx.biometric.BiometricPrompt
import androidx.core.content.ContextCompat
import androidx.core.content.edit

/** Covers the app after a while away until its user shows it is them. */
class Lock(private val activity: AppCompatActivity, private val opened: () -> Unit) {
  private var cover: FrameLayout? = null
  private val content get() = activity.findViewById<View>(android.R.id.content)
  private val window get() = activity.window.decorView as ViewGroup

  val closed get() = cover != null

  fun left() {
    // Still covered: the time away goes on from when it began.
    if (cover == null) activity.kept().edit { putLong(LEFT, System.currentTimeMillis()) }
  }

  fun seen() {
    val on = isOn(activity) && isPossible(activity)
    if (Build.VERSION.SDK_INT >= 33) activity.setRecentsScreenshotEnabled(!on)
    val left = activity.kept().getLong(LEFT, 0)
    val away = System.currentTimeMillis() - left
    if (cover != null || !on || left == 0L || away in 0..AWAY) return
    cover = FrameLayout(activity).apply {
      setBackgroundColor(Look.kept(activity).background)
      isClickable = true
      val unlock = Button(activity).apply {
        setText(R.string.unlock)
        setOnClickListener { ask() }
      }
      addView(unlock, FrameLayout.LayoutParams(WRAP_CONTENT, WRAP_CONTENT, Gravity.CENTER))
    }
    // Over the content rather than in it, which Tauri replaces once it has the page.
    window.addView(cover, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
    content.visibility = View.INVISIBLE
    ask()
  }

  private fun ask() {
    val answered = object : BiometricPrompt.AuthenticationCallback() {
      override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) {
        cover?.let(window::removeView)
        cover = null
        content.visibility = View.VISIBLE
        opened()
      }
    }
    val prompt = BiometricPrompt.PromptInfo.Builder()
      .setTitle(activity.getString(R.string.unlock_drift))
      .setAllowedAuthenticators(ALLOWED)
      .build()
    BiometricPrompt(activity, ContextCompat.getMainExecutor(activity), answered).authenticate(prompt)
  }

  companion object {
    private const val LEFT = "left"
    private const val ON = "lock"
    private const val AWAY = 5 * 60 * 1000L
    private const val ALLOWED = BIOMETRIC_WEAK or DEVICE_CREDENTIAL

    fun isPossible(context: Context) =
      BiometricManager.from(context).canAuthenticate(ALLOWED) == BiometricManager.BIOMETRIC_SUCCESS

    fun isOn(context: Context) = context.kept().getBoolean(ON, true)

    fun set(context: Context, on: Boolean) = context.kept().edit { putBoolean(ON, on) }
  }
}
