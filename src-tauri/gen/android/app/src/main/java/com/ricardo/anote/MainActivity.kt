package com.ricardo.anote

import android.content.Intent
import android.graphics.Color
import android.os.Bundle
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
