package com.ricardo.anote

import android.net.Uri
import android.provider.OpenableColumns
import java.io.File
import java.io.FileInputStream
import java.io.FileOutputStream

/**
 * Reads and writes the files the user picks with the system dialog. On Android the dialog
 * answers with a `content://` address, which Rust cannot open as a path: Rust asks this class to
 * copy the picked file into a file of the app (to read a backup or a keyfile), or to copy a file
 * of the app into the picked one (to save a backup or a new keyfile). See `picked_file.rs`.
 *
 * Replies are "OK:<detail>" or "ERR:<message>", like AttachmentExport.
 */
object PickedFile {
  /** Copies the picked document into [destPath], replacing it. Replies "OK:<bytes copied>". */
  @JvmStatic
  fun copyToFile(uri: String, destPath: String): String {
    val activity = MainActivity.current() ?: return "ERR:" + AppText.t("O aplicativo não está aberto.", "The app is not open.")
    return try {
      val input = activity.applicationContext.contentResolver.openInputStream(Uri.parse(uri))
        ?: return "ERR:" + AppText.t("O Android não abriu o arquivo escolhido.", "Android did not open the chosen file.")
      val copied = input.use { src -> FileOutputStream(destPath).use { dst -> src.copyTo(dst) } }
      "OK:$copied"
    } catch (e: Exception) {
      File(destPath).delete()
      "ERR:${e.message ?: e.javaClass.simpleName}"
    }
  }

  /** Writes the content of [srcPath] into the picked document, replacing what was there. */
  @JvmStatic
  fun copyFromFile(srcPath: String, uri: String): String {
    val activity = MainActivity.current() ?: return "ERR:" + AppText.t("O aplicativo não está aberto.", "The app is not open.")
    val resolver = activity.applicationContext.contentResolver
    val target = Uri.parse(uri)
    return try {
      // "wt" truncates; some providers know only "w", which also creates the file anew there
      val output = try {
        resolver.openOutputStream(target, "wt")
      } catch (e: IllegalArgumentException) {
        resolver.openOutputStream(target, "w")
      } ?: return "ERR:" + AppText.t("O Android não abriu o arquivo escolhido para gravação.", "Android did not open the chosen file for writing.")
      val copied = FileInputStream(srcPath).use { src -> output.use { dst -> src.copyTo(dst) } }
      "OK:$copied"
    } catch (e: Exception) {
      "ERR:${e.message ?: e.javaClass.simpleName}"
    }
  }

  /** The name the user sees for the picked document, or "" when the provider does not say. */
  @JvmStatic
  fun displayName(uri: String): String {
    val activity = MainActivity.current() ?: return ""
    return try {
      activity.applicationContext.contentResolver
        .query(Uri.parse(uri), arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
        ?.use { c -> if (c.moveToFirst()) c.getString(0) else null }
        ?: ""
    } catch (e: Exception) {
      ""
    }
  }
}
