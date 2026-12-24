package dev.drift.remote

import android.content.Intent
import android.os.Bundle
import android.view.View
import android.webkit.WebView
import androidx.activity.OnBackPressedCallback
import androidx.activity.enableEdgeToEdge
import androidx.core.app.NotificationManagerCompat
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat

class MainActivity : TauriActivity() {
  private var page: WebView? = null
  private val lock by lazy { Lock(this) { page?.requestFocus() } }

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    Look.kept(this).dress(this)
    super.onCreate(savedInstanceState)
    if (savedInstanceState == null) Handed.take(this, intent)

    // The WebView keeps clear of the status bar, the navigation bar, a cutout and the keyboard, so the page,
    // its drawers and dialogs, and the composer while typing all sit in the space left.
    val content = findViewById<View>(android.R.id.content)
    ViewCompat.setOnApplyWindowInsetsListener(content) { view, insets ->
      val kinds = WindowInsetsCompat.Type.systemBars() or
        WindowInsetsCompat.Type.displayCutout() or
        WindowInsetsCompat.Type.ime()
      val clear = insets.getInsets(kinds)
      view.setPadding(clear.left, clear.top, clear.right, clear.bottom)
      WindowInsetsCompat.CONSUMED
    }
  }

  /** Back closes what is open in the page, and leaves the app where it is once nothing is. */
  override fun onWebViewCreate(webView: WebView) {
    super.onWebViewCreate(webView)
    page = webView
    webView.setBackgroundColor(Look.kept(this).background)
    // Without the focus the first box tapped after a start gets no keyboard.
    webView.post { webView.requestFocus() }
    onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
      override fun handleOnBackPressed() {
        if (lock.closed) {
          moveTaskToBack(true)
          return
        }
        webView.evaluateJavascript("window.driftBack?.()") { if (it != "true") moveTaskToBack(true) }
      }
    })
  }

  override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    Handed.take(this, intent)
  }

  override fun onStart() {
    super.onStart()
    lock.seen()
  }

  override fun onResume() {
    super.onResume()
    Watching.stop(this)
    NotificationManagerCompat.from(this).cancelAll()
    Events.tell("shown")
  }

  // The system lets an app start staying awake only while it is still seen.
  override fun onPause() {
    super.onPause()
    Watching.start(this)
  }

  override fun onStop() {
    super.onStop()
    lock.left()
    Events.tell("hidden")
  }
}
