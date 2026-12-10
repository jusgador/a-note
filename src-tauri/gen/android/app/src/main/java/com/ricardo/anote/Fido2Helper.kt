package com.ricardo.anote

import android.app.Activity
import android.app.AlertDialog
import android.content.Context
import android.content.pm.PackageManager
import android.hardware.usb.UsbConstants
import android.hardware.usb.UsbDevice
import android.hardware.usb.UsbManager
import android.nfc.NfcAdapter
import android.text.InputType
import android.util.Base64
import android.util.Log
import android.view.ViewGroup
import android.view.WindowManager
import android.widget.EditText
import android.widget.FrameLayout
import com.yubico.yubikit.android.YubiKitManager
import com.yubico.yubikit.android.transport.nfc.NfcConfiguration
import com.yubico.yubikit.android.transport.usb.DeviceFilter
import com.yubico.yubikit.android.transport.usb.UsbConfiguration
import com.yubico.yubikit.core.YubiKeyDevice
import com.yubico.yubikit.core.application.CommandState
import com.yubico.yubikit.core.fido.CtapException
import com.yubico.yubikit.core.fido.FidoConnection
import com.yubico.yubikit.core.smartcard.SmartCardConnection
import com.yubico.yubikit.fido.ctap.ClientPin
import com.yubico.yubikit.fido.ctap.Ctap2Session
import com.yubico.yubikit.fido.ctap.PinUvAuthProtocol
import com.yubico.yubikit.fido.ctap.PinUvAuthProtocolV1
import com.yubico.yubikit.fido.ctap.PinUvAuthProtocolV2
import com.yubico.yubikit.fido.webauthn.AuthenticatorData
import java.io.IOException
import java.nio.ByteBuffer
import java.security.SecureRandom
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference

/**
 * FIDO2 security keys over NFC and USB, speaking CTAP2 directly to the key (yubikit-android).
 *
 * It must give the same 32 bytes Windows gets from webauthn.dll with
 * WEBAUTHN_AUTHENTICATOR_HMAC_SECRET_VALUES_FLAG: the CTAP2 hmac-secret of the credential for
 * the raw salt, RP ID "a-note.local". The Android passkey APIs cannot: they need a verified
 * domain and hash the salt (WebAuthn PRF). The secret also depends on whether the user was
 * verified (the key's PIN), so each slot is asked exactly the way Windows asks it: with the PIN
 * when the slot requires it, and also whenever the key has a PIN (webauthn.dll asks for it even
 * when verification is "discouraged").
 *
 * Replies, as BiometricHelper: "OK:<data>", "ERR:<message>" or "CANCEL:<message>".
 */
object Fido2Helper {
  private const val CREDENTIAL_TYPE = "public-key"
  private const val WAIT_SECONDS = 120L
  /**
   * Longest wait for one NFC exchange. yubikit's default (1 s) is shorter than a YubiKey takes to
   * create a credential (key pair and attestation), and Android then reports "Tag was lost".
   */
  private const val NFC_TIMEOUT_MS = 10_000
  private const val SECRET_LEN = 32

  /** When to verify the PIN (android_fido2.rs `PinUse`): never, always, if the key has one. */
  private const val PIN_NEVER = 0
  private const val PIN_REQUIRED = 1
  private const val PIN_IF_SET = 2

  private const val LOG_TAG = "ANoteFido2"

  private val random = SecureRandom()
  private val worker = Executors.newSingleThreadExecutor()

  /** The step under way, for logcat and error messages ("adb logcat -s ANoteFido2"). */
  @Volatile
  private var step = "-"

  private fun step(name: String) {
    step = name
    Log.i(LOG_TAG, "step: $name")
  }

  /**
   * The key's PIN for one operation (which may take two key contacts), and whether the key has
   * already accepted it: then a refusal is not the user's mistake, and asking again would only
   * spend the key's PIN attempts.
   */
  private class PinHolder {
    var pin: CharArray? = null
    var accepted = false
    fun clear() {
      pin?.fill('\u0000')
      pin = null
    }
  }

  private class Cancelled : Exception()
  private class UserError(message: String) : Exception(message)
  /** The operation needs the PIN and it was not asked for yet. */
  private class NeedPin(message: String?) : Exception(message)
  private class WrongPin(val retries: Int?) : Exception()

  private class Texts(val pt: Boolean) {
    fun t(p: String, e: String) = if (pt) p else e
  }

  // ==========================================================================================
  // Entry points (JNI, from android_fido2.rs)
  // ==========================================================================================

  @JvmStatic
  fun isAvailable(): Boolean {
    val ctx: Context = MainActivity.current() ?: return false
    return NfcAdapter.getDefaultAdapter(ctx) != null ||
      ctx.packageManager.hasSystemFeature(PackageManager.FEATURE_USB_HOST)
  }

  /**
   * Creates a non-discoverable credential with hmac-secret and reads its secret for `saltB64`,
   * asked the way later unlocks will ask. Two contacts with the key, as on Windows: one creates
   * the credential, the other reads the secret (each NFC tap powers the key up afresh).
   * Reply: "OK:<credentialIdB64>:<secretB64>".
   */
  @JvmStatic
  @Synchronized
  fun enroll(
    rpId: String,
    rpName: String,
    userIdB64: String,
    userName: String,
    userDisplayName: String,
    requirePin: Boolean,
    saltB64: String,
    title: String,
    pt: Boolean
  ): String {
    val tx = Texts(pt)
    val activity = MainActivity.current()
      ?: return "ERR:" + tx.t("Tela principal do aplicativo indisponível.", "The app's main screen is unavailable.")
    val pins = PinHolder()
    return reply(tx) {
      val userId = b64(userIdB64)
      val salt = b64(saltB64)
      step("enroll: start (requirePin=$requirePin)")
      var keyHasPin = false

      // 1. The credential
      val credentialId = runWithPin(
        activity, title, tx, pins, askPinFirst = requirePin,
        waiting = tx.t(
          "Etapa 1 de 2: encoste a chave na parte de trás do celular (NFC) ou conecte-a na porta USB.",
          "Step 1 of 2: hold the key against the back of the phone (NFC) or plug it into the USB port."
        )
      ) { session, ui ->
        val info = session.cachedInfo
        requireHmacSecret(info, tx)
        keyHasPin = info.options["clientPin"] == true
        Log.i(LOG_TAG, "key: versions=${info.versions} clientPin=$keyHasPin protocols=${info.pinUvAuthProtocols} makeCredUvNotRqd=${info.options["makeCredUvNotRqd"]}")
        if (requirePin && !keyHasPin) {
          throw UserError(tx.t(
            "Esta chave ainda não tem PIN. Defina um PIN nela (no Yubico Authenticator, ou no Windows em Configurações > Contas > Opções de entrada > Chave de segurança) ou cadastre-a sem exigir PIN.",
            "This key has no PIN yet. Set one (in Yubico Authenticator, or in Windows under Settings > Accounts > Sign-in options > Security key) or register it without requiring a PIN."
          ))
        }
        // A key with a PIN is verified on Windows even when the slot does not require it, and
        // the secret differs with verification: ask for the PIN to get the same one
        if (keyHasPin && pins.pin == null) {
          throw NeedPin(tx.t(
            "Esta chave tem PIN. Como o Windows pede o PIN dela para abrir o cofre, ele também é usado aqui.",
            "This key has a PIN. As Windows asks for it to open the vault, it is used here too."
          ))
        }
        val proto = protocolFor(info)
        val clientPin = ClientPin(session, proto)
        val mcHash = randomBytes(32)
        var mcParam: ByteArray? = null
        var mcProto: Int? = null
        if (pins.pin != null) {
          step("enroll: PIN token (mc)")
          val token = pinToken(clientPin, info, pins, ClientPin.PIN_PERMISSION_MC, rpId, tx)
          mcParam = proto.authenticate(token, mcHash)
          mcProto = proto.version
        }
        ui.status(tx.t("Criando a credencial. Toque na chave se ela piscar…", "Creating the credential. Touch the key if it blinks…"))
        step("enroll: makeCredential")
        val created = try {
          session.makeCredential(
            mcHash,
            mapOf("id" to rpId, "name" to rpName),
            mapOf("id" to userId, "name" to userName, "displayName" to userDisplayName),
            listOf(
              mapOf("type" to CREDENTIAL_TYPE, "alg" to -7), // ES256
              mapOf("type" to CREDENTIAL_TYPE, "alg" to -257) // RS256
            ),
            null,
            mapOf("hmac-secret" to true),
            null,
            mcParam,
            mcProto,
            null,
            ui.state
          )
        } catch (e: CtapException) {
          if (pins.pin == null && e.ctapError == CtapException.ERR_PUAT_REQUIRED) {
            throw NeedPin(tx.t("Esta chave exige o PIN para cadastrar credenciais.", "This key requires its PIN to register credentials."))
          }
          throw e
        }
        val authData = AuthenticatorData.parseFrom(ByteBuffer.wrap(created.authenticatorData))
        val id = authData.attestedCredentialData?.credentialId
          ?: throw UserError(tx.t("A chave não devolveu o identificador da credencial.", "The key returned no credential id."))
        if (authData.extensions?.get("hmac-secret") != true) {
          throw UserError(tx.t("Esta chave não ativou a extensão hmac-secret.", "This key did not enable the hmac-secret extension."))
        }
        step("enroll: credential created")
        enc(id)
      }

      // 2. Its secret for the slot's salt, asked the way unlocking will ask
      val secretB64 = runWithPin(
        activity, title, tx, pins, askPinFirst = false,
        waiting = tx.t(
          "Etapa 2 de 2: afaste a chave e encoste-a de novo (ou, no USB, toque nela quando piscar) para obter o segredo que abre o cofre.",
          "Step 2 of 2: move the key away and hold it up again (or, on USB, touch it when it blinks) to get the secret that opens the vault."
        )
      ) { session, ui ->
        val info = session.cachedInfo
        val proto = protocolFor(info)
        val clientPin = ClientPin(session, proto)
        ui.status(tx.t("Obtendo o segredo. Toque na chave se ela piscar…", "Getting the secret. Touch the key if it blinks…"))
        val secret = try {
          hmacSecret(session, clientPin, info, rpId, b64(credentialId), salt, if (keyHasPin) pins else null, ui, tx)
        } catch (e: CtapException) {
          if (e.ctapError == CtapException.ERR_NO_CREDENTIALS) {
            throw UserError(tx.t(
              "Esta não é a chave da etapa 1. Comece o cadastro de novo com uma chave só.",
              "This is not the key from step 1. Start the registration again with a single key."
            ))
          }
          throw e
        }
        step("enroll: done")
        enc(secret)
      }
      "OK:$credentialId:$secretB64"
    }.also { pins.clear() }
  }

  /**
   * Asks the key held up or plugged in for the secret of whichever of the vault's credentials it
   * holds. `spec` has one line per slot: "<credentialIdB64> <saltB64> <0|1|2>" (PIN never,
   * required, if the key has one). Reply: "OK:<line index>:<secretB64>".
   */
  @JvmStatic
  @Synchronized
  fun getHmacSecret(rpId: String, spec: String, title: String, pt: Boolean): String {
    val tx = Texts(pt)
    val activity = MainActivity.current()
      ?: return "ERR:" + tx.t("Tela principal do aplicativo indisponível.", "The app's main screen is unavailable.")
    return reply(tx) {
      val slots = spec.lines().filter { it.isNotBlank() }.map { line ->
        val parts = line.trim().split(' ')
        Triple(b64(parts[0]), b64(parts[1]), parts[2].toInt())
      }
      if (slots.isEmpty()) throw UserError(tx.t("Nenhuma chave cadastrada.", "No key registered."))
      // Only when every key of the vault needs it: otherwise the key held up says whether it does
      val askPinFirst = slots.all { it.third == PIN_REQUIRED }
      val pins = PinHolder()
      try {
        step("unlock: start (${slots.size} slot(s))")
        runWithPin(
          activity, title, tx, pins, askPinFirst,
          waiting = tx.t(
            "Encoste a chave na parte de trás do celular (NFC) ou conecte-a na porta USB.",
            "Hold the key against the back of the phone (NFC) or plug it into the USB port."
          )
        ) { session, ui ->
          val info = session.cachedInfo
          requireHmacSecret(info, tx)
          step("unlock: find credential")
          val index = findCredential(session, info, rpId, slots.map { it.first })
            ?: throw UserError(tx.t(
              "Esta chave não está cadastrada neste cofre.",
              "This key is not registered in this vault."
            ))
          val (credentialId, salt, mode) = slots[index]
          val usePin = when (mode) {
            PIN_REQUIRED -> true
            PIN_NEVER -> false
            else -> info.options["clientPin"] == true
          }
          if (usePin && pins.pin == null) throw NeedPin(null)
          if (usePin && info.options["clientPin"] != true) {
            throw UserError(tx.t(
              "Esta chave foi cadastrada com PIN, mas agora não tem PIN. Sem ele o segredo é outro: use a Chave de Recuperação.",
              "This key was registered with a PIN but has none now. Without it the secret differs: use the Recovery Key."
            ))
          }
          val proto = protocolFor(info)
          val clientPin = ClientPin(session, proto)
          ui.status(tx.t("Chave encontrada. Toque nela se piscar…", "Key found. Touch it if it blinks…"))
          val secret = hmacSecret(session, clientPin, info, rpId, credentialId, salt, if (usePin) pins else null, ui, tx)
          step("unlock: done")
          "OK:$index:" + enc(secret)
        }
      } finally {
        pins.clear()
      }
    }
  }

  // ==========================================================================================
  // CTAP2
  // ==========================================================================================

  private fun requireHmacSecret(info: Ctap2Session.InfoData, tx: Texts) {
    if (!info.extensions.contains("hmac-secret")) {
      throw UserError(tx.t(
        "Esta chave não tem a extensão hmac-secret, necessária para abrir o cofre.",
        "This key lacks the hmac-secret extension needed to open the vault."
      ))
    }
  }

  private fun protocolFor(info: Ctap2Session.InfoData): PinUvAuthProtocol =
    if (info.pinUvAuthProtocols.contains(PinUvAuthProtocolV2.VERSION)) PinUvAuthProtocolV2()
    else PinUvAuthProtocolV1()

  private fun pinToken(
    clientPin: ClientPin,
    info: Ctap2Session.InfoData,
    pins: PinHolder,
    permission: Int,
    rpId: String,
    tx: Texts
  ): ByteArray {
    val pin = pins.pin ?: throw NeedPin(null)
    val scoped = ClientPin.isTokenSupported(info)
    return try {
      clientPin.getPinToken(pin, if (scoped) permission else null, if (scoped) rpId else null)
        .also {
          pins.accepted = true
          Log.i(LOG_TAG, "PIN accepted (permission=$permission, scoped=$scoped, protocol=${clientPin.pinUvAuth.version})")
        }
    } catch (e: CtapException) {
      Log.w(LOG_TAG, "PIN token refused at '$step': CTAP 0x%02X".format(e.ctapError.toInt() and 0xff))
      if (e.ctapError == CtapException.ERR_PIN_INVALID) {
        val retries = try { clientPin.pinRetries.count } catch (_: Exception) { null }
        // The key accepted this very PIN a moment ago: something else is wrong, and asking for
        // the PIN again would only spend the key's attempts
        if (pins.accepted) {
          throw UserError(tx.t(
            "A chave recusou o PIN que ela mesma tinha aceitado há pouco (etapa \"$step\"). Para não gastar as tentativas do PIN, o app parou aqui." +
              (if (retries != null) " Restam $retries tentativas." else "") +
              " Para relatar o problema, abra uma issue no repositório do A Note com o registro: adb logcat -s ANoteFido2",
            "The key refused the PIN it had just accepted (step \"$step\"). To avoid spending PIN attempts, the app stopped here." +
              (if (retries != null) " $retries attempts left." else "") +
              " To report this, open an issue in the A Note repository with the log: adb logcat -s ANoteFido2"
          ))
        }
        throw WrongPin(retries)
      }
      throw e
    }
  }

  /**
   * Which of `credentialIds` this key holds, without asking for a touch (up = false). The key
   * answers for the first one of the list it knows; lists go in chunks of the size it accepts.
   */
  private fun findCredential(
    session: Ctap2Session,
    info: Ctap2Session.InfoData,
    rpId: String,
    credentialIds: List<ByteArray>
  ): Int? {
    val maxLen = info.maxCredentialIdLength ?: Int.MAX_VALUE
    val chunkSize = (info.maxCredentialCountInList ?: 1).coerceAtLeast(1)
    val candidates = credentialIds.withIndex().filter { it.value.size <= maxLen }
    for (chunk in candidates.chunked(chunkSize)) {
      val allowList = chunk.map { mapOf("type" to CREDENTIAL_TYPE, "id" to it.value) }
      val answer = try {
        session.getAssertions(rpId, randomBytes(32), allowList, null, mapOf("up" to false), null, null, null)
      } catch (e: CtapException) {
        if (e.ctapError == CtapException.ERR_NO_CREDENTIALS) continue
        throw e
      }
      val used = answer.firstOrNull()?.credential?.get("id") as? ByteArray
      if (used == null) {
        // With a single credential asked for, the key may leave it out of the answer
        if (chunk.size == 1) return chunk[0].index
        continue
      }
      chunk.firstOrNull { it.value.contentEquals(used) }?.let { return it.index }
    }
    return null
  }

  /** CTAP2 hmac-secret of `credentialId` for the raw `salt`, verified with `pin` if given. */
  private fun hmacSecret(
    session: Ctap2Session,
    clientPin: ClientPin,
    info: Ctap2Session.InfoData,
    rpId: String,
    credentialId: ByteArray,
    salt: ByteArray,
    pins: PinHolder?,
    ui: KeyUi,
    tx: Texts
  ): ByteArray {
    require(salt.size == SECRET_LEN)
    val proto = clientPin.pinUvAuth
    val clientDataHash = randomBytes(32)
    var pinParam: ByteArray? = null
    var pinProto: Int? = null
    if (pins != null) {
      step("PIN token (ga)")
      val token = pinToken(clientPin, info, pins, ClientPin.PIN_PERMISSION_GA, rpId, tx)
      pinParam = proto.authenticate(token, clientDataHash)
      pinProto = proto.version
    }
    step("getAssertion (hmac-secret, pin=${pins != null})")
    val shared = clientPin.sharedSecret
    val keyAgreement = shared.first
    val sharedSecret = shared.second
    val saltEnc = proto.encrypt(sharedSecret, salt)
    val extension = mutableMapOf<Int, Any>(
      1 to keyAgreement,
      2 to saltEnc,
      3 to proto.authenticate(sharedSecret, saltEnc)
    )
    if (proto.version != PinUvAuthProtocolV1.VERSION) extension[4] = proto.version

    val answer = session.getAssertions(
      rpId,
      clientDataHash,
      listOf(mapOf("type" to CREDENTIAL_TYPE, "id" to credentialId)),
      mapOf("hmac-secret" to extension),
      null,
      pinParam,
      pinProto,
      ui.state
    )
    val authData = AuthenticatorData.parseFrom(ByteBuffer.wrap(answer.first().authenticatorData))
    val encrypted = authData.extensions?.get("hmac-secret") as? ByteArray
      ?: throw UserError(ui.tx.t("A chave não devolveu o segredo hmac-secret.", "The key returned no hmac-secret."))
    val secret = proto.decrypt(sharedSecret, encrypted)
    if (secret.size != SECRET_LEN) {
      throw UserError(ui.tx.t("A chave devolveu um segredo de tamanho inesperado.", "The key returned a secret of unexpected size."))
    }
    return secret
  }

  // ==========================================================================================
  // Waiting for the key, PIN and dialogs
  // ==========================================================================================

  /** The waiting dialog of one attempt, and the command state the key's keep-alives reach. */
  private class KeyUi(val activity: Activity, val tx: Texts, private val dialog: AtomicReference<AlertDialog?>) {
    val state = object : CommandState() {
      override fun onKeepAliveStatus(status: Byte) {
        if (status == STATUS_UPNEEDED) status(tx.t("Toque na chave (o contato dourado ou o botão).", "Touch the key (its gold contact or button)."))
      }
    }

    fun status(message: String) {
      activity.runOnUiThread { dialog.get()?.setMessage(message) }
    }
  }

  /**
   * Runs `op` with the key, asking for the PIN when it is needed (before the key is held up when
   * `askPinFirst`, which saves a second NFC tap) and again when the user typed it wrong. The PIN
   * stays in `pins` for the next step of the same operation; the caller clears it.
   */
  private fun runWithPin(
    activity: Activity,
    title: String,
    tx: Texts,
    pins: PinHolder,
    askPinFirst: Boolean,
    waiting: String,
    op: (Ctap2Session, KeyUi) -> String
  ): String {
    if (askPinFirst && pins.pin == null) pins.pin = askPin(activity, title, tx, null) ?: throw Cancelled()
    var attempts = 0
    while (true) {
      attempts++
      try {
        return withKey(activity, title, tx, waiting, op)
      } catch (e: NeedPin) {
        if (pins.pin != null || attempts > 3) throw e
        pins.pin = askPin(activity, title, tx, e.message) ?: throw Cancelled()
      } catch (e: WrongPin) {
        if (attempts > 5) throw e
        pins.clear()
        val note = if (e.retries != null) {
          tx.t("PIN incorreto. Restam ${e.retries} tentativas antes de a chave bloquear o PIN.",
            "Wrong PIN. ${e.retries} attempts left before the key blocks its PIN.")
        } else {
          tx.t("PIN incorreto.", "Wrong PIN.")
        }
        pins.pin = askPin(activity, title, tx, note) ?: throw Cancelled()
      }
    }
  }

  /** Shows the waiting dialog, takes the first key held up (NFC) or plugged in (USB). */
  private fun withKey(
    activity: Activity,
    title: String,
    tx: Texts,
    waiting: String,
    op: (Ctap2Session, KeyUi) -> String
  ): String {
    val done = CountDownLatch(1)
    val finished = AtomicBoolean(false)
    val outcome = AtomicReference<Outcome?>(null)
    val taken = AtomicBoolean(false)
    val dialog = AtomicReference<AlertDialog?>(null)
    val ui = KeyUi(activity, tx, dialog)
    val manager = YubiKitManager(activity)

    // The first outcome wins: the key's answer, Cancel, or the timeout
    fun finish(result: Result<String>) {
      if (finished.compareAndSet(false, true)) {
        outcome.set(Outcome(result.getOrNull(), result.exceptionOrNull()))
        done.countDown()
      }
    }

    fun handle(device: YubiKeyDevice) {
      if (!taken.compareAndSet(false, true)) return
      Log.i(LOG_TAG, "key connected: ${device.transport}")
      ui.status(tx.t("Chave encontrada. Não a afaste…", "Key found. Keep it in place…"))
      finish(runCatching { openSession(device).use { session -> op(session, ui) } })
    }

    var nfcOn = false
    onUi(activity) {
      val d = AlertDialog.Builder(activity)
        .setTitle(title)
        .setMessage(waiting)
        .setCancelable(false)
        .setNegativeButton(tx.t("Cancelar", "Cancel")) { _, _ ->
          ui.state.cancel()
          finish(Result.failure(Cancelled()))
        }
        .create()
      d.show()
      dialog.set(d)
      nfcOn = try {
        manager.startNfcDiscovery(
          NfcConfiguration().skipNdefCheck(true).timeout(NFC_TIMEOUT_MS),
          activity
        ) { device -> handle(device) }
        true
      } catch (_: Exception) {
        false
      }
    }
    manager.startUsbDiscovery(
      UsbConfiguration().handlePermissions(true).setDeviceFilter(FidoUsbFilter)
    ) { device -> worker.execute { handle(device) } }

    if (!done.await(WAIT_SECONDS, TimeUnit.SECONDS)) {
      ui.state.cancel()
      finish(Result.failure(UserError(tx.t(
        "Tempo esgotado esperando a chave física.",
        "Timed out waiting for the security key."
      ))))
    }
    onUi(activity) {
      if (nfcOn) runCatching { manager.stopNfcDiscovery(activity) }
      dialog.get()?.dismiss()
    }
    runCatching { manager.stopUsbDiscovery() }
    val o = outcome.get()!!
    o.error?.let { throw it }
    return o.value!!
  }

  private class Outcome(val value: String?, val error: Throwable?)

  private fun openSession(device: YubiKeyDevice): Ctap2Session =
    if (device.supportsConnection(FidoConnection::class.java)) {
      Ctap2Session(device.openConnection(FidoConnection::class.java))
    } else {
      Ctap2Session(device.openConnection(SmartCardConnection::class.java))
    }

  /** Asks for the key's PIN in a native dialog, so it never goes through the web view. */
  private fun askPin(activity: Activity, title: String, tx: Texts, note: String?): CharArray? {
    val done = CountDownLatch(1)
    val result = AtomicReference<CharArray?>(null)
    onUi(activity) {
      val field = EditText(activity).apply {
        inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD
        hint = tx.t("PIN da chave", "Key PIN")
        isSingleLine = true
      }
      val frame = FrameLayout(activity).apply {
        val pad = (20 * activity.resources.displayMetrics.density).toInt()
        setPadding(pad, pad / 2, pad, 0)
        addView(field, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))
      }
      val message = listOfNotNull(
        note,
        tx.t("Digite o PIN da chave física (não é a senha do cofre).", "Enter the security key's PIN (not the vault password).")
      ).joinToString("\n\n")
      val d = AlertDialog.Builder(activity)
        .setTitle(title)
        .setMessage(message)
        .setView(frame)
        .setCancelable(false)
        .setPositiveButton("OK") { _, _ ->
          val text = field.text
          result.set(CharArray(text.length) { text[it] })
          text.clear()
          done.countDown()
        }
        .setNegativeButton(tx.t("Cancelar", "Cancel")) { _, _ ->
          field.text.clear()
          done.countDown()
        }
        .create()
      d.window?.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_STATE_VISIBLE)
      d.show()
      field.requestFocus()
    }
    done.await()
    return result.get()?.takeIf { it.isNotEmpty() }
  }

  private fun onUi(activity: Activity, block: () -> Unit) {
    val done = CountDownLatch(1)
    activity.runOnUiThread {
      try { block() } finally { done.countDown() }
    }
    done.await()
  }

  /** YubiKeys, and other keys exposing a plain HID interface (no keyboard or mouse protocol). */
  private object FidoUsbFilter : DeviceFilter() {
    override fun checkUsbDevice(manager: UsbManager, device: UsbDevice): Boolean {
      if (device.vendorId == YubiKeyDevice.YUBICO_VENDOR_ID) return true
      for (i in 0 until device.interfaceCount) {
        val itf = device.getInterface(i)
        if (itf.interfaceClass == UsbConstants.USB_CLASS_HID &&
          itf.interfaceSubclass == 0 && itf.interfaceProtocol == 0
        ) return true
      }
      return false
    }
  }

  // ==========================================================================================
  // Helpers
  // ==========================================================================================

  private fun reply(tx: Texts, block: () -> String): String =
    try {
      block()
    } catch (_: Cancelled) {
      "CANCEL:" + tx.t("Operação com a chave física cancelada pelo usuário.", "Security key operation canceled by the user.")
    } catch (e: UserError) {
      "ERR:" + e.message
    } catch (e: NeedPin) {
      "ERR:" + (e.message ?: tx.t("A chave exige o PIN.", "The key requires its PIN."))
    } catch (e: WrongPin) {
      "ERR:" + tx.t("PIN incorreto.", "Wrong PIN.")
    } catch (e: CtapException) {
      Log.w(LOG_TAG, "CTAP error at '$step': 0x%02X".format(e.ctapError.toInt() and 0xff))
      "ERR:" + ctapMessage(e, tx) + tx.t(" (etapa: $step)", " (step: $step)")
    } catch (e: IOException) {
      Log.w(LOG_TAG, "I/O error at '$step': ${e.message}")
      "ERR:" + tx.t(
        "A comunicação com a chave foi interrompida (afastou-se do NFC ou foi desconectada?). Tente de novo: ${e.message ?: ""}",
        "Communication with the key was interrupted (moved away from NFC or unplugged?). Try again: ${e.message ?: ""}"
      )
    } catch (e: Throwable) {
      Log.w(LOG_TAG, "error at '$step'", e)
      "ERR:" + tx.t("Erro na chave física: ", "Security key error: ") + (e.message ?: e.javaClass.simpleName) +
        tx.t(" (etapa: $step)", " (step: $step)")
    }

  private fun ctapMessage(e: CtapException, tx: Texts): String = when (e.ctapError) {
    CtapException.ERR_PIN_BLOCKED -> tx.t(
      "O PIN desta chave está bloqueado. Só redefinindo a chave, o que apaga as credenciais dela.",
      "This key's PIN is blocked. Only resetting the key, which erases its credentials, unblocks it."
    )
    CtapException.ERR_PIN_AUTH_BLOCKED -> tx.t(
      "Muitos PINs errados seguidos. Afaste ou desconecte a chave e tente de novo.",
      "Too many wrong PINs in a row. Remove or unplug the key and try again."
    )
    CtapException.ERR_PIN_NOT_SET -> tx.t("Esta chave não tem PIN.", "This key has no PIN.")
    CtapException.ERR_NO_CREDENTIALS -> tx.t("Esta chave não está cadastrada neste cofre.", "This key is not registered in this vault.")
    CtapException.ERR_KEEPALIVE_CANCEL -> tx.t("Operação com a chave física cancelada.", "Security key operation canceled.")
    CtapException.ERR_USER_ACTION_TIMEOUT, CtapException.ERR_ACTION_TIMEOUT ->
      tx.t("Tempo esgotado aguardando o toque na chave.", "Timed out waiting for a touch on the key.")
    CtapException.ERR_OPERATION_DENIED -> tx.t("A chave recusou a operação.", "The key denied the operation.")
    CtapException.ERR_UV_BLOCKED -> tx.t("A verificação da chave está bloqueada.", "The key's verification is blocked.")
    else -> tx.t("Erro da chave física (CTAP 0x%02X).", "Security key error (CTAP 0x%02X).").format(e.ctapError.toInt() and 0xff)
  }

  private fun randomBytes(n: Int) = ByteArray(n).also { random.nextBytes(it) }
  private fun b64(s: String): ByteArray = Base64.decode(s.trim(), Base64.DEFAULT)
  private fun enc(b: ByteArray): String = Base64.encodeToString(b, Base64.NO_WRAP)
}
