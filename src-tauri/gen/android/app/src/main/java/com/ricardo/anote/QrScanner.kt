package com.ricardo.anote

import android.Manifest
import android.annotation.SuppressLint
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import android.net.Uri
import android.os.Bundle
import android.provider.Settings
import android.util.Log
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.widget.Button
import android.widget.FrameLayout
import android.widget.TextView
import androidx.activity.ComponentActivity
import androidx.activity.OnBackPressedCallback
import androidx.activity.result.contract.ActivityResultContracts
import androidx.camera.core.CameraSelector
import androidx.camera.view.CameraController
import androidx.camera.view.LifecycleCameraController
import androidx.camera.view.PreviewView
import androidx.core.content.ContextCompat
import java.util.concurrent.CountDownLatch
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference
import zxingcpp.BarcodeReader

/**
 * Reads one QR code with the back camera: the pairing code a computer shows for local network
 * sync. Decoding is done on the device by zxing-cpp (Apache-2.0); nothing is sent anywhere and
 * Google Play services are not needed.
 *
 * Replies (lan/commands.rs): "OK:<text>", "CANCEL:", "DENIED:" (camera permission refused) or
 * "ERR:<message>".
 */
object QrScanner {
  private const val LOG_TAG = "ANoteQr"
  /** Longest a reading may stay open; the user can cancel sooner. */
  private const val WAIT_MINUTES = 10L

  private val pending = AtomicReference<Pending?>(null)

  internal class Pending {
    val done = CountDownLatch(1)
    val reply = AtomicReference("CANCEL:")
    val finished = AtomicBoolean(false)

    fun finish(value: String) {
      if (finished.compareAndSet(false, true)) {
        reply.set(value)
        done.countDown()
      }
    }
  }

  internal fun current(): Pending? = pending.get()

  /** Opens the reader and waits for its answer. Called from Rust, never on the main thread. */
  @JvmStatic
  @Synchronized
  fun scan(pt: Boolean): String {
    val activity = MainActivity.current()
      ?: return "ERR:" + if (pt) "Tela principal do aplicativo indisponível." else "The app's main screen is unavailable."
    val request = Pending()
    pending.set(request)
    try {
      activity.runOnUiThread {
        val intent = Intent(activity, QrScanActivity::class.java)
          .putExtra(QrScanActivity.EXTRA_PT, pt)
        activity.startActivity(intent)
      }
      if (!request.done.await(WAIT_MINUTES, TimeUnit.MINUTES)) {
        request.finish("CANCEL:")
      }
      return request.reply.get()
    } catch (e: Exception) {
      Log.w(LOG_TAG, "scan failed", e)
      return "ERR:" + (e.message ?: e.toString())
    } finally {
      pending.compareAndSet(request, null)
    }
  }

  /** The app's page in the system settings, where the camera permission can be given back. */
  @JvmStatic
  fun openAppSettings(): String {
    val context: Context = MainActivity.current() ?: return "ERR:no activity"
    val intent = Intent(
      Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
      Uri.fromParts("package", context.packageName, null)
    ).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    context.startActivity(intent)
    return "OK:"
  }
}

/** Full-screen camera with a frame to aim at and a Cancel button. */
class QrScanActivity : ComponentActivity() {
  companion object {
    const val EXTRA_PT = "pt"
  }

  private var controller: LifecycleCameraController? = null
  private var analysis: ExecutorService? = null
  private val reader = BarcodeReader().apply {
    options.formats = setOf(BarcodeReader.Format.QR_CODE)
  }

  private fun finishWith(reply: String) {
    QrScanner.current()?.finish(reply)
    finish()
  }

  private val askCamera =
    registerForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
      if (granted) startCamera() else finishWith("DENIED:")
    }

  override fun onCreate(savedInstanceState: Bundle?) {
    super.onCreate(savedInstanceState)
    if (QrScanner.current() == null) {
      // Opened without anyone waiting (the app was restored, for example): nothing to do
      finish()
      return
    }
    val pt = intent.getBooleanExtra(EXTRA_PT, true)
    setContentView(buildLayout(pt))
    onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
      override fun handleOnBackPressed() = finishWith("CANCEL:")
    })
    if (ContextCompat.checkSelfPermission(this, Manifest.permission.CAMERA) ==
      PackageManager.PERMISSION_GRANTED
    ) {
      startCamera()
    } else {
      askCamera.launch(Manifest.permission.CAMERA)
    }
  }

  private lateinit var preview: PreviewView

  private fun dp(value: Float): Int =
    TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_DIP, value, resources.displayMetrics).toInt()

  private fun buildLayout(pt: Boolean): View {
    val root = FrameLayout(this)
    root.setBackgroundColor(Color.BLACK)
    preview = PreviewView(this)
    root.addView(preview, FrameLayout.LayoutParams(-1, -1))
    root.addView(AimFrame(this), FrameLayout.LayoutParams(-1, -1))

    val hint = TextView(this).apply {
      text = if (pt) "Aponte para o QR code na tela do computador" else "Point at the QR code on the computer's screen"
      setTextColor(Color.WHITE)
      textSize = 16f
      gravity = Gravity.CENTER
      setPadding(dp(16f), dp(10f), dp(16f), dp(10f))
      setBackgroundColor(0x99000000.toInt())
    }
    root.addView(hint, FrameLayout.LayoutParams(-2, -2, Gravity.TOP or Gravity.CENTER_HORIZONTAL).apply {
      topMargin = dp(72f)
      leftMargin = dp(24f)
      rightMargin = dp(24f)
    })

    val cancel = Button(this).apply {
      text = if (pt) "Cancelar" else "Cancel"
      setOnClickListener { finishWith("CANCEL:") }
    }
    root.addView(cancel, FrameLayout.LayoutParams(-2, -2, Gravity.BOTTOM or Gravity.CENTER_HORIZONTAL).apply {
      bottomMargin = dp(72f)
    })
    return root
  }

  @SuppressLint("UnsafeOptInUsageError")
  private fun startCamera() {
    val executor = Executors.newSingleThreadExecutor()
    analysis = executor
    val camera = LifecycleCameraController(this)
    camera.cameraSelector = CameraSelector.DEFAULT_BACK_CAMERA
    camera.setEnabledUseCases(CameraController.IMAGE_ANALYSIS)
    camera.setImageAnalysisAnalyzer(executor) { image ->
      val text = try {
        image.use { reader.read(it) }.firstOrNull { !it.text.isNullOrEmpty() }?.text
      } catch (e: Throwable) {
        Log.w("ANoteQr", "decode failed", e)
        null
      }
      if (text != null) {
        runOnUiThread { finishWith("OK:$text") }
      }
    }
    camera.bindToLifecycle(this)
    preview.controller = camera
    controller = camera
  }

  override fun onDestroy() {
    controller?.unbind()
    controller = null
    analysis?.shutdown()
    analysis = null
    // Closed any other way (the system, a swipe from recent apps): the caller stops waiting
    if (isFinishing) QrScanner.current()?.finish("CANCEL:")
    super.onDestroy()
  }
}

/** Darkens the screen around a square in the middle, where the QR code should go. */
private class AimFrame(context: Context) : View(context) {
  private val shade = Paint().apply { color = 0x73000000 }
  private val border = Paint(Paint.ANTI_ALIAS_FLAG).apply {
    color = Color.WHITE
    style = Paint.Style.STROKE
    strokeWidth = 4f * context.resources.displayMetrics.density
  }
  private val hole = Path()
  private val box = RectF()

  override fun onDraw(canvas: Canvas) {
    val side = minOf(width, height) * 0.7f
    val left = (width - side) / 2f
    val top = (height - side) / 2f
    box.set(left, top, left + side, top + side)
    val radius = 16f * resources.displayMetrics.density
    hole.reset()
    hole.fillType = Path.FillType.EVEN_ODD
    hole.addRect(0f, 0f, width.toFloat(), height.toFloat(), Path.Direction.CW)
    hole.addRoundRect(box, radius, radius, Path.Direction.CW)
    canvas.drawPath(hole, shade)
    canvas.drawRoundRect(box, radius, radius, border)
  }
}
