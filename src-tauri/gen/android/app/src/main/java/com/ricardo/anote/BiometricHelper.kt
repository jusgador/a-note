package com.ricardo.anote

import android.os.Build
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.KeyProperties
import android.util.Base64
import androidx.biometric.BiometricManager
import androidx.biometric.BiometricPrompt
import androidx.core.content.ContextCompat
import java.security.KeyStore
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicReference
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

object BiometricHelper {
  private const val KEYSTORE_PROVIDER = "AndroidKeyStore"
  private const val KEY_ALIAS_PREFIX = "anote_bio_"
  private const val AES_GCM_TRANSFORMATION = "AES/GCM/NoPadding"
  private const val GCM_TAG_BITS = 128
  private const val GCM_IV_LEN = 12

  private fun keyAlias(slotId: String): String = "$KEY_ALIAS_PREFIX$slotId"

  @JvmStatic
  fun isAvailable(): Boolean {
    val activity = MainActivity.current() ?: return false
    val bm = BiometricManager.from(activity)
    return bm.canAuthenticate(BiometricManager.Authenticators.BIOMETRIC_STRONG) ==
      BiometricManager.BIOMETRIC_SUCCESS
  }

  @JvmStatic
  fun getDeviceModel(): String {
    val manufacturer = (Build.MANUFACTURER ?: "").trim()
    val model = (Build.MODEL ?: "Android").trim()
    if (manufacturer.isEmpty() || model.lowercase().startsWith(manufacturer.lowercase())) {
      return model
    }
    val cap = manufacturer.replaceFirstChar { it.uppercase() }
    return "$cap $model"
  }

  @JvmStatic
  fun deleteKey(slotId: String) {
    try {
      val ks = KeyStore.getInstance(KEYSTORE_PROVIDER)
      ks.load(null)
      val alias = keyAlias(slotId)
      if (ks.containsAlias(alias)) {
        ks.deleteEntry(alias)
      }
    } catch (_: Throwable) {
      // Best-effort cleanup
    }
  }

  private fun generateBiometricKey(alias: String): SecretKey {
    val ks = KeyStore.getInstance(KEYSTORE_PROVIDER)
    ks.load(null)
    if (ks.containsAlias(alias)) {
      ks.deleteEntry(alias)
    }

    val keyGen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE_PROVIDER)
    val builder = KeyGenParameterSpec.Builder(
      alias,
      KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
    )
      .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
      .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
      .setKeySize(256)
      .setUserAuthenticationRequired(true)

    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
      builder.setUserAuthenticationParameters(0, KeyProperties.AUTH_BIOMETRIC_STRONG)
    } else {
      @Suppress("DEPRECATION")
      builder.setUserAuthenticationValidityDurationSeconds(-1)
    }

    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.N) {
      builder.setInvalidatedByBiometricEnrollment(true)
    }

    keyGen.init(builder.build())
    return keyGen.generateKey()
  }

  private fun loadBiometricKey(alias: String): SecretKey? {
    val ks = KeyStore.getInstance(KEYSTORE_PROVIDER)
    ks.load(null)
    return ks.getKey(alias, null) as? SecretKey
  }

  private fun authenticateWithCrypto(
    activity: MainActivity,
    cipher: Cipher,
    title: String,
    subtitle: String,
    cancelLabel: String,
    onCipherAuthenticated: (Cipher) -> String
  ): String {
    val resultRef = AtomicReference<String>("ERR:Tempo esgotado aguardando biometria.")
    val latch = CountDownLatch(1)

    activity.runOnUiThread {
      try {
        val executor = ContextCompat.getMainExecutor(activity)
        val callback = object : BiometricPrompt.AuthenticationCallback() {
          override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) {
            try {
              val authedCipher = result.cryptoObject?.cipher
                ?: throw IllegalStateException(AppText.t("Objeto criptográfico biométrico indisponível.", "The biometric crypto object is unavailable."))
              resultRef.set(onCipherAuthenticated(authedCipher))
            } catch (e: Throwable) {
              resultRef.set("ERR:" + AppText.t("Falha na operação criptográfica do Keystore: ", "Keystore crypto operation failed: ") + (e.message ?: e.javaClass.simpleName))
            } finally {
              latch.countDown()
            }
          }

          override fun onAuthenticationError(errorCode: Int, errString: CharSequence) {
            val msg = if (
              errorCode == BiometricPrompt.ERROR_USER_CANCELED ||
              errorCode == BiometricPrompt.ERROR_NEGATIVE_BUTTON ||
              errorCode == BiometricPrompt.ERROR_CANCELED
            ) {
              AppText.t("Verificação biométrica cancelada pelo usuário.", "Biometric verification canceled.")
            } else {
              AppText.t("Erro na biometria", "Biometrics error") + " ($errorCode): $errString"
            }
            resultRef.set("ERR:$msg")
            latch.countDown()
          }

          override fun onAuthenticationFailed() {
            // Keep prompt open so user can retry finger placement
          }
        }

        val prompt = BiometricPrompt(activity, executor, callback)
        val info = BiometricPrompt.PromptInfo.Builder()
          .setTitle(title)
          .setSubtitle(subtitle)
          .setNegativeButtonText(cancelLabel)
          .setAllowedAuthenticators(BiometricManager.Authenticators.BIOMETRIC_STRONG)
          .build()

        prompt.authenticate(info, BiometricPrompt.CryptoObject(cipher))
      } catch (e: Throwable) {
        resultRef.set("ERR:Falha ao abrir BiometricPrompt: ${e.message ?: e.javaClass.simpleName}")
        latch.countDown()
      }
    }

    latch.await(120, TimeUnit.SECONDS)
    return resultRef.get()
  }

  @JvmStatic
  fun encryptWithBiometric(
    slotId: String,
    plaintextB64: String,
    title: String,
    subtitle: String,
    cancelLabel: String
  ): String {
    val activity = MainActivity.current()
      ?: return "ERR:" + AppText.t("Tela principal do aplicativo indisponível.", "The app's main screen is unavailable.")
    if (!isAvailable()) {
      return "ERR:" + AppText.t("Biometria forte (impressão digital) não está configurada neste aparelho.", "Strong biometrics (fingerprint) is not set up on this device.")
    }

    return try {
      val plaintext = Base64.decode(plaintextB64.trim(), Base64.DEFAULT)
      val alias = keyAlias(slotId)
      val secretKey = generateBiometricKey(alias)
      val cipher = Cipher.getInstance(AES_GCM_TRANSFORMATION)
      cipher.init(Cipher.ENCRYPT_MODE, secretKey)

      val res = authenticateWithCrypto(activity, cipher, title, subtitle, cancelLabel) { authed ->
        val iv = authed.iv
        val ciphertext = authed.doFinal(plaintext)
        val combined = ByteArray(iv.size + ciphertext.size)
        System.arraycopy(iv, 0, combined, 0, iv.size)
        System.arraycopy(ciphertext, 0, combined, iv.size, ciphertext.size)
        "OK:" + Base64.encodeToString(combined, Base64.NO_WRAP)
      }
      if (!res.startsWith("OK:")) {
        deleteKey(slotId)
      }
      res
    } catch (e: Throwable) {
      deleteKey(slotId)
      "ERR:Erro ao preparar chave no Android Keystore: ${e.message ?: e.javaClass.simpleName}"
    }
  }

  @JvmStatic
  fun decryptWithBiometric(
    slotId: String,
    sealedB64: String,
    title: String,
    subtitle: String,
    cancelLabel: String
  ): String {
    val activity = MainActivity.current()
      ?: return "ERR:" + AppText.t("Tela principal do aplicativo indisponível.", "The app's main screen is unavailable.")
    if (!isAvailable()) {
      return "ERR:" + AppText.t("Biometria forte não está disponível neste aparelho.", "Strong biometrics is not available on this device.")
    }

    return try {
      val combined = Base64.decode(sealedB64.trim(), Base64.DEFAULT)
      if (combined.size <= GCM_IV_LEN + 16) {
        return "ERR:" + AppText.t("Dados biométricos locais corrompidos.", "The local biometric data is corrupted.")
      }
      val iv = combined.copyOfRange(0, GCM_IV_LEN)
      val ciphertext = combined.copyOfRange(GCM_IV_LEN, combined.size)

      val alias = keyAlias(slotId)
      val secretKey = loadBiometricKey(alias)
        ?: return "GONE:" + AppText.t("A chave da biometria não existe mais neste aparelho. Destrave com a senha-mestra ou a Chave de Recuperação e cadastre a biometria de novo.", "The biometrics key no longer exists on this device. Unlock with the master password or the Recovery Key and set up biometrics again.")

      val cipher = Cipher.getInstance(AES_GCM_TRANSFORMATION)
      try {
        cipher.init(Cipher.DECRYPT_MODE, secretKey, GCMParameterSpec(GCM_TAG_BITS, iv))
      } catch (_: KeyPermanentlyInvalidatedException) {
        deleteKey(slotId)
        return "GONE:" + AppText.t("Uma digital nova foi cadastrada neste aparelho (ou todas foram apagadas), e por segurança a chave da biometria foi invalidada. Destrave com a senha-mestra ou a Chave de Recuperação e cadastre a biometria de novo.", "A new fingerprint was added on this device (or all were removed), so for security the biometrics key was invalidated. Unlock with the master password or the Recovery Key and set up biometrics again.")
      }

      authenticateWithCrypto(activity, cipher, title, subtitle, cancelLabel) { authed ->
        val plaintext = authed.doFinal(ciphertext)
        "OK:" + Base64.encodeToString(plaintext, Base64.NO_WRAP)
      }
    } catch (e: Throwable) {
      "ERR:" + AppText.t("Erro ao decifrar chave biométrica: ", "Error decrypting the biometrics key: ") + (e.message ?: e.javaClass.simpleName)
    }
  }
}
