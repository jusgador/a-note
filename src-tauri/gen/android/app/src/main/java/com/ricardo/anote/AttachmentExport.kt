package com.ricardo.anote

import android.content.ContentValues
import android.os.Build
import android.os.Environment
import android.provider.MediaStore
import java.io.File

/**
 * Saves a decrypted attachment in the phone's Download folder. In the WebView a link with
 * `download` does nothing, so the "Download" button of an attachment comes here through Rust.
 *
 * Android 10 and newer: MediaStore, which needs no storage permission; the file shows up in
 * Download and in the Files app, and a name already in use gets " (1)" from the system.
 * Android 7 to 9: the app's own Download folder (Android/data/com.ricardo.anote/files/Download),
 * the only one writable there without asking for storage permission.
 *
 * Replies are "OK:<where it was saved>" or "ERR:<message>", like BiometricHelper.
 */
object AttachmentExport {
  @JvmStatic
  fun saveToDownloads(fileName: String, mimeType: String, data: ByteArray): String {
    val activity = MainActivity.current() ?: return "ERR:" + AppText.t("O aplicativo não está aberto.", "The app is not open.")
    val context = activity.applicationContext
    val name = safeName(fileName)
    val mime = mimeType.ifBlank { "application/octet-stream" }
    return try {
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
        val resolver = context.contentResolver
        val values = ContentValues().apply {
          put(MediaStore.Downloads.DISPLAY_NAME, name)
          put(MediaStore.Downloads.MIME_TYPE, mime)
          put(MediaStore.Downloads.RELATIVE_PATH, Environment.DIRECTORY_DOWNLOADS)
          // Hidden from other apps until the content is complete
          put(MediaStore.Downloads.IS_PENDING, 1)
        }
        val uri = resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)
          ?: return "ERR:" + AppText.t("O Android não criou o arquivo em Download.", "Android did not create the file in Download.")
        try {
          val out = resolver.openOutputStream(uri)
            ?: throw IllegalStateException(AppText.t("O Android não abriu o arquivo para gravação.", "Android did not open the file for writing."))
          out.use { it.write(data) }
          resolver.update(
            uri,
            ContentValues().apply { put(MediaStore.Downloads.IS_PENDING, 0) },
            null,
            null
          )
        } catch (e: Exception) {
          resolver.delete(uri, null, null)
          throw e
        }
        // The system may have renamed it (" (1)") when the name was taken
        val saved = resolver.query(uri, arrayOf(MediaStore.Downloads.DISPLAY_NAME), null, null, null)
          ?.use { c -> if (c.moveToFirst()) c.getString(0) else null } ?: name
        "OK:${Environment.DIRECTORY_DOWNLOADS}/$saved"
      } else {
        val dir = context.getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS)
          ?: return "ERR:" + AppText.t("O armazenamento do aparelho não está disponível.", "The device storage is not available.")
        dir.mkdirs()
        val target = uniqueFile(dir, name)
        target.writeBytes(data)
        "OK:${target.absolutePath}"
      }
    } catch (e: Exception) {
      "ERR:${e.message ?: e.javaClass.simpleName}"
    }
  }

  /** Keeps the name readable but never a path: no folder separators, no hidden or empty name. */
  private fun safeName(fileName: String): String {
    val cleaned = fileName
      .replace(Regex("[\\\\/:*?\"<>|\\u0000-\\u001f]"), "_")
      .trim()
      .trimStart('.')
      .take(200)
    return cleaned.ifBlank { "anexo" }
  }

  private fun uniqueFile(dir: File, name: String): File {
    var candidate = File(dir, name)
    if (!candidate.exists()) return candidate
    val dot = name.lastIndexOf('.')
    val base = if (dot > 0) name.substring(0, dot) else name
    val ext = if (dot > 0) name.substring(dot) else ""
    var n = 1
    while (candidate.exists()) {
      candidate = File(dir, "$base ($n)$ext")
      n++
    }
    return candidate
  }
}
