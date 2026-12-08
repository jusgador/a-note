package com.ricardo.anote

import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Seals small local secrets (the cloud OAuth tokens) with an AES-256-GCM key kept in the
 * Android Keystore. The key never leaves the Keystore and needs no fingerprint, so background
 * sync keeps working; what it adds is that a copy of the app's files is useless off this device.
 *
 * Replies are "OK:<base64>" or "ERR:<message>", like BiometricHelper.
 */
object LocalSecretCipher {
  private const val KEYSTORE_PROVIDER = "AndroidKeyStore"
  private const val KEY_ALIAS = "anote_local_secrets_v1"
  private const val TRANSFORMATION = "AES/GCM/NoPadding"
  private const val GCM_TAG_BITS = 128
  private const val GCM_IV_LEN = 12
  // Binds every sealed value to this use of the key
  private val AAD = "A Note local secrets v1".toByteArray(Charsets.UTF_8)

  private fun keyStore(): KeyStore = KeyStore.getInstance(KEYSTORE_PROVIDER).apply { load(null) }

  private fun existingKey(): SecretKey? = keyStore().getKey(KEY_ALIAS, null) as? SecretKey

  private fun createKey(): SecretKey {
    val keyGen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE_PROVIDER)
    keyGen.init(
      KeyGenParameterSpec.Builder(
        KEY_ALIAS,
        KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
      )
        .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
        .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
        .setKeySize(256)
        .setUserAuthenticationRequired(false)
        .build()
    )
    return keyGen.generateKey()
  }

  // Synchronized: two first calls at once would each create a key, and the value sealed with
  // the one overwritten could never be opened.
  @JvmStatic
  @Synchronized
  fun protect(plaintextB64: String): String {
    return try {
      val plaintext = Base64.decode(plaintextB64.trim(), Base64.DEFAULT)
      val key = existingKey() ?: createKey()
      val cipher = Cipher.getInstance(TRANSFORMATION)
      cipher.init(Cipher.ENCRYPT_MODE, key)
      cipher.updateAAD(AAD)
      val iv = cipher.iv
      val ciphertext = cipher.doFinal(plaintext)
      val combined = ByteArray(iv.size + ciphertext.size)
      System.arraycopy(iv, 0, combined, 0, iv.size)
      System.arraycopy(ciphertext, 0, combined, iv.size, ciphertext.size)
      "OK:" + Base64.encodeToString(combined, Base64.NO_WRAP)
    } catch (e: Throwable) {
      "ERR:Falha ao cifrar com o Android Keystore: ${e.message ?: e.javaClass.simpleName}"
    }
  }

  @JvmStatic
  @Synchronized
  fun unprotect(sealedB64: String): String {
    return try {
      val combined = Base64.decode(sealedB64.trim(), Base64.DEFAULT)
      if (combined.size < GCM_IV_LEN + GCM_TAG_BITS / 8) {
        return "ERR:Dado cifrado local corrompido."
      }
      val key = existingKey()
        ?: return "ERR:" + AppText.t("A chave do Android Keystore que protegia este dado não existe mais.", "The Android Keystore key that protected this data no longer exists.")
      val cipher = Cipher.getInstance(TRANSFORMATION)
      cipher.init(
        Cipher.DECRYPT_MODE,
        key,
        GCMParameterSpec(GCM_TAG_BITS, combined, 0, GCM_IV_LEN)
      )
      cipher.updateAAD(AAD)
      val plaintext = cipher.doFinal(combined, GCM_IV_LEN, combined.size - GCM_IV_LEN)
      "OK:" + Base64.encodeToString(plaintext, Base64.NO_WRAP)
    } catch (e: Throwable) {
      "ERR:Falha ao decifrar com o Android Keystore: ${e.message ?: e.javaClass.simpleName}"
    }
  }
}
