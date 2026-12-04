package routee.phone

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import org.json.JSONArray
import org.json.JSONObject
import uniffi.routee_phone.Credentials
import uniffi.routee_phone.PhoneIdentity
import java.io.File
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * The phone's key and the pairing with routee, in one file encrypted with an AES-256-GCM key
 * that lives in Android Keystore and never leaves it (docs/phone.md, "At rest").
 *
 * The Keystore key doesn't require the user to authenticate: the link to routee has to keep
 * working while the phone is locked, so routee can ring. Approving is still gated on an
 * unlocked phone, which routee checks on every yes.
 */
class SecureStore(context: Context) {
    private val file = File(context.noBackupFilesDir, "routee-pairing.bin")

    data class Saved(val identity: PhoneIdentity, val credentials: Credentials, val pcName: String)

    fun load(): Saved? {
        if (!file.exists()) return null
        return try {
            val blob = file.readBytes()
            val iv = blob.copyOfRange(0, IV_LEN)
            val cipher = Cipher.getInstance(TRANSFORM)
            cipher.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, iv))
            val json = JSONObject(String(cipher.doFinal(blob.copyOfRange(IV_LEN, blob.size)), Charsets.UTF_8))
            val id = PhoneIdentity(certDer = b64(json.getString("cert")), keyPkcs8 = b64(json.getString("key")))
            val addrs = json.getJSONArray("addrs").let { a -> List(a.length()) { a.getString(it) } }
            val creds = Credentials(
                deviceId = json.getString("device_id"),
                serverFingerprint = json.getString("server_fp"),
                secret = b64(json.getString("secret")),
                addrs = addrs,
                port = json.getInt("port").toUShort(),
                relay = json.optString("relay").ifEmpty { null },
            )
            Saved(id, creds, json.optString("pc_name", "routee"))
        } catch (e: Exception) {
            // Unreadable (Keystore key gone, file damaged): pair again.
            null
        }
    }

    fun save(saved: Saved) {
        val json = JSONObject()
            .put("cert", b64(saved.identity.certDer))
            .put("key", b64(saved.identity.keyPkcs8))
            .put("device_id", saved.credentials.deviceId)
            .put("server_fp", saved.credentials.serverFingerprint)
            .put("secret", b64(saved.credentials.secret))
            .put("addrs", JSONArray(saved.credentials.addrs))
            .put("port", saved.credentials.port.toInt())
            .put("pc_name", saved.pcName)
            .put("relay", saved.credentials.relay ?: "")
        val cipher = Cipher.getInstance(TRANSFORM)
        cipher.init(Cipher.ENCRYPT_MODE, key())
        val sealed = cipher.doFinal(json.toString().toByteArray(Charsets.UTF_8))
        val tmp = File(file.parentFile, file.name + ".tmp")
        tmp.writeBytes(cipher.iv + sealed)
        if (!tmp.renameTo(file)) {
            file.delete()
            tmp.renameTo(file)
        }
    }

    /** Forgets the pairing and deletes the Keystore key, so the old file can't be read again. */
    fun clear() {
        file.delete()
        val ks = KeyStore.getInstance(KEYSTORE).apply { load(null) }
        if (ks.containsAlias(ALIAS)) ks.deleteEntry(ALIAS)
    }

    private fun key(): SecretKey {
        val ks = KeyStore.getInstance(KEYSTORE).apply { load(null) }
        (ks.getEntry(ALIAS, null) as? KeyStore.SecretKeyEntry)?.let { return it.secretKey }
        val gen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE)
        gen.init(
            KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .setRandomizedEncryptionRequired(true)
                .build()
        )
        return gen.generateKey()
    }

    private fun b64(bytes: ByteArray): String = Base64.encodeToString(bytes, Base64.NO_WRAP)
    private fun b64(text: String): ByteArray = Base64.decode(text, Base64.NO_WRAP)

    private companion object {
        const val KEYSTORE = "AndroidKeyStore"
        const val ALIAS = "routee-pairing"
        const val TRANSFORM = "AES/GCM/NoPadding"
        const val IV_LEN = 12
    }
}
