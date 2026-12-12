package routee.phone

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import org.json.JSONArray
import org.json.JSONObject
import uniffi.routee_phone.Credentials
import uniffi.routee_phone.PhoneIdentity
import routee.phone.logic.Pairings
import java.io.File
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * The phone's key and the pairing with routee, in one file encrypted with an AES-256-GCM key
 * that lives in Android Keystore and never leaves it.
 *
 * The Keystore key doesn't require the user to authenticate: the link to routee has to keep
 * working while the phone is locked, so routee can notify. Approving is still gated on an
 * unlocked phone, which routee checks on every yes.
 */
class SecureStore(context: Context) {
    private val file = File(context.noBackupFilesDir, "routee-pairing.bin")

    data class Saved(val identity: PhoneIdentity, val credentials: Credentials, val pcName: String)

    /** The active pairing, or null when not paired. */
    fun load(): Saved? = loadAll().current

    /** Every paired PC and which one is active. Unreadable or missing: none. */
    fun loadAll(): Pairings<Saved> {
        if (!file.exists()) return Pairings()
        return try {
            val blob = file.readBytes()
            val iv = blob.copyOfRange(0, IV_LEN)
            val cipher = Cipher.getInstance(TRANSFORM)
            cipher.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, iv))
            val json = JSONObject(String(cipher.doFinal(blob.copyOfRange(IV_LEN, blob.size)), Charsets.UTF_8))
            if (json.has("pairings")) {
                val arr = json.getJSONArray("pairings")
                Pairings(List(arr.length()) { read(arr.getJSONObject(it)) }, json.optInt("active", 0))
            } else {
                // Saved before the phone could keep several PCs: one pairing at the top level.
                Pairings(listOf(read(json)), 0)
            }
        } catch (e: Exception) {
            // Unreadable (Keystore key gone, file damaged): pair again.
            Pairings()
        }
    }

    private fun read(json: JSONObject): Saved {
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
        return Saved(id, creds, json.optString("pc_name", "routee"))
    }

    private fun write(saved: Saved): JSONObject = JSONObject()
        .put("cert", b64(saved.identity.certDer))
        .put("key", b64(saved.identity.keyPkcs8))
        .put("device_id", saved.credentials.deviceId)
        .put("server_fp", saved.credentials.serverFingerprint)
        .put("secret", b64(saved.credentials.secret))
        .put("addrs", JSONArray(saved.credentials.addrs))
        .put("port", saved.credentials.port.toInt())
        .put("pc_name", saved.pcName)
        .put("relay", saved.credentials.relay ?: "")

    /** Adds a pairing and makes it the active one. The same PC paired again replaces its entry. */
    fun save(saved: Saved) = saveAll(loadAll().add(saved) { it.credentials.serverFingerprint })

    /** Makes entry [index] the active one. */
    fun select(index: Int) = saveAll(loadAll().select(index))

    /** Forgets the active PC only. Returns what's left; the Keystore key goes with the last one. */
    fun removeActive(): Pairings<Saved> {
        val rest = loadAll().removeActive()
        if (rest.items.isEmpty()) clear() else saveAll(rest)
        return rest
    }

    private fun saveAll(all: Pairings<Saved>) {
        val json = JSONObject()
            .put("active", all.active)
            .put("pairings", JSONArray().also { a -> all.items.forEach { a.put(write(it)) } })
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

    /** Forgets every pairing and deletes the Keystore key, so the old file can't be read again. */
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
