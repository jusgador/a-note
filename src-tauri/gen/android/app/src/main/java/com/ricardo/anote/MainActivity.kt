package com.ricardo.anote

import android.content.Intent
import android.graphics.Color
import android.os.Bundle
import android.os.Environment
import android.view.MotionEvent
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

    /** The sheet for writing by hand is open: the pen's side button erases (see dispatchTouchEvent). */
    @Volatile
    private var handwritingSheetOpen = false

    /** Called from Rust (commands.rs, set_handwriting_sheet_open) as the sheet opens and closes. */
    @JvmStatic
    fun setHandwritingSheetOpen(open: Boolean) {
      handwritingSheetOpen = open
    }
  }

  /** The stylus touch going on started with the side button held: it reaches the page as an eraser. */
  private var penErasing = false

  /**
   * The S Pen's side button, held as the pen touches the screen, erases on the handwriting sheet.
   * Android reports it (BUTTON_STYLUS_PRIMARY), but the WebView drops it before the page: the
   * page's pointer events have no button. An eraser tip does reach it (`buttons` 32), so such a
   * touch goes on as an eraser tip, until the pen lifts. Pressing the button in the middle of a
   * stroke does nothing. The way the Readest app solved it (its issue #8090).
   *
   * Only while the sheet is open: elsewhere the button keeps doing what Samsung gives it, such as
   * selecting text.
   */
  override fun dispatchTouchEvent(event: MotionEvent): Boolean {
    val action = event.actionMasked
    if (action == MotionEvent.ACTION_DOWN) {
      penErasing = handwritingSheetOpen &&
        event.getToolType(0) == MotionEvent.TOOL_TYPE_STYLUS &&
        (event.buttonState and MotionEvent.BUTTON_STYLUS_PRIMARY) != 0
    }
    if (!penErasing) return super.dispatchTouchEvent(event)
    val eraser = asEraser(event)
    try {
      return super.dispatchTouchEvent(eraser)
    } finally {
      eraser.recycle()
      if (action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_CANCEL) penErasing = false
    }
  }

  /** A copy of the event, with its points in between, where the stylus is an eraser tip. */
  private fun asEraser(event: MotionEvent): MotionEvent {
    val count = event.pointerCount
    val properties = Array(count) { i ->
      MotionEvent.PointerProperties().also {
        event.getPointerProperties(i, it)
        if (it.toolType == MotionEvent.TOOL_TYPE_STYLUS) it.toolType = MotionEvent.TOOL_TYPE_ERASER
      }
    }
    // `historical` -1: the event's own position, after the points in between
    fun coords(historical: Int) = Array(count) { i ->
      MotionEvent.PointerCoords().also {
        if (historical < 0) event.getPointerCoords(i, it) else event.getHistoricalPointerCoords(i, historical, it)
      }
    }
    val history = event.historySize
    val copy = MotionEvent.obtain(
      event.downTime,
      if (history > 0) event.getHistoricalEventTime(0) else event.eventTime,
      event.action,
      count,
      properties,
      coords(if (history > 0) 0 else -1),
      event.metaState,
      // Without the button: with it, the WebView would take the touch to select text
      event.buttonState and MotionEvent.BUTTON_STYLUS_PRIMARY.inv(),
      event.xPrecision,
      event.yPrecision,
      event.deviceId,
      event.edgeFlags,
      event.source,
      event.flags
    )
    for (h in 1 until history) copy.addBatch(event.getHistoricalEventTime(h), coords(h), event.metaState)
    if (history > 0) copy.addBatch(event.eventTime, coords(-1), event.metaState)
    return copy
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

  /**
   * The WebView's camera code (generated by Tauri, RustWebChromeClient) has the camera write each
   * photo to a file in Android/data/<app>/files/Pictures and hands it to the page, which attaches
   * it to the note (encrypted, in an encrypted vault). That file is never deleted there, and a
   * cancelled capture leaves an empty one: this clears them, so no photo stays outside the vault.
   * [removeEmpty]: files the camera never wrote (cancelled). [removeFilledOlderThanMs]: photos
   * written at least that long ago, already read by the page; null keeps them.
   */
  internal fun clearCameraFiles(removeEmpty: Boolean, removeFilledOlderThanMs: Long?) {
    val dir = getExternalFilesDir(Environment.DIRECTORY_PICTURES) ?: return
    val now = System.currentTimeMillis()
    dir.listFiles()?.forEach { file ->
      if (!file.isFile) return@forEach
      val remove = if (file.length() == 0L) {
        removeEmpty
      } else {
        removeFilledOlderThanMs != null && now - file.lastModified() >= removeFilledOlderThanMs
      }
      if (remove) file.delete()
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
    // Whatever a previous run left behind (the app closed before going to the background)
    clearCameraFiles(removeEmpty = true, removeFilledOlderThanMs = 0L)
  }

  override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    keepPairLink(intent)
  }

  override fun onResume() {
    super.onResume()
    currentRef = WeakReference(this)
    // Back from the camera: a cancelled capture left an empty file. A photo just taken is kept
    // until the page has read it.
    clearCameraFiles(removeEmpty = true, removeFilledOlderThanMs = null)
  }

  override fun onPause() {
    // Photos the page has had time to read. An empty file may be the target of the capture that
    // is opening now, so it stays.
    clearCameraFiles(removeEmpty = false, removeFilledOlderThanMs = 5_000L)
    super.onPause()
  }

  override fun onDestroy() {
    if (currentRef?.get() === this) {
      currentRef = null
    }
    super.onDestroy()
  }
}
