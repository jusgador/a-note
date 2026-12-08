package com.ricardo.anote

import java.util.Locale

/**
 * Texts of the helpers that Rust does not pass a language to. They follow the phone's language,
 * as the app itself does on Android unless a language is chosen in its settings.
 */
internal object AppText {
  fun t(pt: String, en: String): String =
    if (Locale.getDefault().language == "pt") pt else en
}
