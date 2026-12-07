package com.ricardo.anote

import android.content.Intent
import android.graphics.Color
import android.os.Bundle
import android.webkit.WebView
import androidx.activity.OnBackPressedCallback
import androidx.activity.SystemBarStyle
import androidx.activity.enableEdgeToEdge
import java.lang.ref.WeakReference

class MainActivity : TauriActivity() {
  companion object {
    @Volatile
    private var currentRef: WeakReference<MainActivity>? = null

    @JvmStatic
    fun current(): MainActivity? = currentRef?.get()

    /** A pairing link (anote://pair?d=...) that opened the app and was not handled yet. */
    @Volatile
    private var pendingPairLink: String? = null

    /** Called from Rust (lan/commands.rs): hands the link over once. */
    @JvmStatic
    fun takePendingPairLink(): String? {
      val link = pendingPairLink
      pendingPairLink = null
      return link
    }
  }

  // Android's Back goes to the page first (src/androidBack.ts): it closes the topmost window,
  // menu or screen of the app. With none open, Android does what it always does. Wry's own
  // handling (WebView history) is off: the WebView skips history entries added without a tap.
  override val handleBackNavigation: Boolean = false

  override fun onWebViewCreate(webView: WebView) {
    super.onWebViewCreate(webView)
    onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
      override fun handleOnBackPressed() {
        webView.evaluateJavascript("window.__anoteBack ? window.__anoteBack() : false") { handled ->
          if (handled != "true") {
            isEnabled = false
            onBackPressedDispatcher.onBackPressed()
            isEnabled = true
          }
        }
      }
    })
  }

  private fun keepPairLink(intent: Intent?) {
    val data = intent?.data ?: return
    if (intent.action == Intent.ACTION_VIEW && data.scheme == "anote" && data.host == "pair") {
      pendingPairLink = data.toString()
    }
  }

  override fun onCreate(savedInstanceState: Bundle?) {
    currentRef = WeakReference(this)
    enableEdgeToEdge(
      statusBarStyle = SystemBarStyle.light(Color.TRANSPARENT, Color.TRANSPARENT),
      navigationBarStyle = SystemBarStyle.light(Color.TRANSPARENT, Color.TRANSPARENT)
    )
    super.onCreate(savedInstanceState)
    keepPairLink(intent)
  }

  override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    keepPairLink(intent)
  }

  override fun onResume() {
    super.onResume()
    currentRef = WeakReference(this)
  }

  override fun onDestroy() {
    if (currentRef?.get() === this) {
      currentRef = null
    }
    super.onDestroy()
  }
}
