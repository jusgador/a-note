package com.ricardo.anote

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
  }

  override fun onCreate(savedInstanceState: Bundle?) {
    currentRef = WeakReference(this)
    enableEdgeToEdge(
      statusBarStyle = SystemBarStyle.light(Color.TRANSPARENT, Color.TRANSPARENT),
      navigationBarStyle = SystemBarStyle.light(Color.TRANSPARENT, Color.TRANSPARENT)
    )
    super.onCreate(savedInstanceState)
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
