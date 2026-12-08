package de.gitoodo.app.mobile

import android.annotation.SuppressLint
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.ContentResolver
import android.content.Context
import android.content.Intent
import android.media.AudioAttributes
import android.net.Uri
import android.os.Build
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import com.google.firebase.FirebaseApp
import com.google.firebase.FirebaseOptions
import com.google.firebase.messaging.FirebaseMessaging
import com.google.firebase.messaging.FirebaseMessagingService
import com.google.firebase.messaging.RemoteMessage
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.IvParameterSpec
import javax.crypto.spec.SecretKeySpec
import org.json.JSONObject

/** The local watch's channel (src-mobile/src/notify.rs, `CHANNEL`): pushes ring the same way. */
private const val CHANNEL = "questions"

/** The extra of a tapped push notification: the item as JSON (`{"account","repo","number"}`). */
const val EXTRA_OPEN = "gitoodo-open"

/**
 * Pushes through Firebase Cloud Messaging (docs/mobile.md, "Push"): the relay sends a data
 * message `{"gitoodo":"1","k":kind,"c":sealed}`; this service opens `c` with the push half's copy
 * of the device key and shows what the local watch shows (title, "New question · owner/repo#7",
 * chime). A tap opens the item ([EXTRA_OPEN], read by [WatchPlugin]). Without the key, or with
 * content that does not open (Android before 9 has no ChaCha20-Poly1305), it says only
 * "New question". While the app is in the front it shows nothing: the list's next check shows
 * the item and sounds (#2113). A new token waits for the app's next start, which registers it.
 */
class PushService : FirebaseMessagingService() {
  override fun onMessageReceived(message: RemoteMessage) {
    val data = message.data
    if (data["gitoodo"] != "1") return
    // In the front the list shows the item and sounds itself (#2113), as on iOS.
    if (WatchPlugin.front) return
    val approval = data["k"] == "approval"
    val content = data["c"]?.let { PushKey.open(this, it) }
    show(this, approval, content)
  }

  override fun onNewToken(token: String) {
    // Registered on the app's next start (src-mobile/src/push.rs asks for the token then).
  }

  companion object {
    @SuppressLint("MissingPermission") // checked: areNotificationsEnabled covers the permission
    fun show(context: Context, approval: Boolean, content: JSONObject?) {
      val manager = NotificationManagerCompat.from(context)
      if (!manager.areNotificationsEnabled()) return
      channel(context)
      val label = context.getString(if (approval) R.string.push_approval else R.string.push_question)
      val count = content?.optInt("count", 1) ?: 1
      val repo = content?.optString("repo").orEmpty()
      val title = content?.optString("title").orEmpty()
      val number = content?.optLong("number", 0) ?: 0
      val item = content != null && repo.isNotEmpty() && title.isNotEmpty() && number > 0
      val open = Intent(context, MainActivity::class.java)
        .addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_NEW_TASK)
      val id: Int
      val builder = NotificationCompat.Builder(context, CHANNEL)
        .setSmallIcon(R.drawable.ic_stat_gitoodo)
        .setColor(0xFF29AEA9.toInt())
        .setAutoCancel(true)
        .setPriority(NotificationCompat.PRIORITY_HIGH)
        .setCategory(NotificationCompat.CATEGORY_MESSAGE)
        .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
      // Everything waiting, as the list counts it: launchers that show counts take it.
      val waiting = content?.optInt("waiting", -1) ?: -1
      if (waiting > 0) builder.setNumber(waiting)
      if (item) {
        val target = JSONObject()
          .put("account", content!!.optString("account"))
          .put("repo", repo)
          .put("number", number.toString())
        open.putExtra(EXTRA_OPEN, target.toString())
        id = "${target.optString("account")} $repo#$number".hashCode()
        builder.setContentTitle(title).setContentText("$label · $repo#$number")
      } else {
        id = if (approval) 2 else 1
        builder.setContentTitle(if (count > 1) context.getString(R.string.push_many, count) else label)
      }
      val tap = PendingIntent.getActivity(
        context,
        id,
        open,
        PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
      )
      try {
        manager.notify(id, builder.setContentIntent(tap).build())
      } catch (err: SecurityException) {
        // The permission went away in between.
      }
    }

    /** The channel the Rust side creates with the page's words; the same here if it is missing. */
    private fun channel(context: Context) {
      if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
      val system = context.getSystemService(NotificationManager::class.java)
      if (system.getNotificationChannel(CHANNEL) != null) return
      val channel = NotificationChannel(
        CHANNEL,
        context.getString(R.string.push_channel),
        NotificationManager.IMPORTANCE_HIGH,
      )
      channel.description = context.getString(R.string.push_channel_hint)
      channel.enableVibration(true)
      channel.setSound(
        Uri.parse("${ContentResolver.SCHEME_ANDROID_RESOURCE}://${context.packageName}/raw/gitoodo_chime"),
        AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_NOTIFICATION).build(),
      )
      system.createNotificationChannel(channel)
    }

    /**
     * Firebase for this build: the project's values come from `firebase.properties` at build
     * time (app/build.gradle.kts, not in the repository). `false` without them: no push here.
     */
    fun firebase(context: Context): Boolean {
      if (FirebaseApp.getApps(context).isNotEmpty()) return true
      if (BuildConfig.FIREBASE_APP_ID.isEmpty()) return false
      val options = FirebaseOptions.Builder()
        .setApplicationId(BuildConfig.FIREBASE_APP_ID)
        .setApiKey(BuildConfig.FIREBASE_API_KEY)
        .setProjectId(BuildConfig.FIREBASE_PROJECT_ID)
        .setGcmSenderId(BuildConfig.FIREBASE_SENDER_ID)
        .build()
      return try {
        FirebaseApp.initializeApp(context, options)
        true
      } catch (err: IllegalStateException) {
        false
      }
    }

    /** The FCM token, or `null` without Firebase or when it does not answer. */
    fun token(context: Context, answer: (String?) -> Unit) {
      if (!firebase(context)) {
        answer(null)
        return
      }
      try {
        FirebaseMessaging.getInstance().token.addOnCompleteListener { task ->
          answer(if (task.isSuccessful) task.result else null)
        }
      } catch (err: Exception) {
        answer(null)
      }
    }
  }
}

/**
 * The push half's copy of the device key (`{"device","key"}`, `Paired::push_secret`): encrypted
 * with an AES key of the Android Keystore in the app's private preferences, like the pairing.
 */
object PushKey {
  private const val ALIAS = "gitoodo-push"
  private const val PREFS = "gitoodo-push"
  private const val ENTRY = "secret"

  private fun keystoreKey(): SecretKey {
    val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
    (store.getKey(ALIAS, null) as? SecretKey)?.let { return it }
    val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
    generator.init(
      KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
        .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
        .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
        .build(),
    )
    return generator.generateKey()
  }

  fun save(context: Context, secret: String?) {
    val prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit()
    if (secret == null) {
      prefs.remove(ENTRY).apply()
      return
    }
    val cipher = Cipher.getInstance("AES/GCM/NoPadding")
    cipher.init(Cipher.ENCRYPT_MODE, keystoreKey())
    val sealed = cipher.iv + cipher.doFinal(secret.toByteArray(Charsets.UTF_8))
    prefs.putString(ENTRY, Base64.encodeToString(sealed, Base64.NO_WRAP)).apply()
  }

  private fun load(context: Context): JSONObject? {
    val stored = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getString(ENTRY, null)
      ?: return null
    return try {
      val bytes = Base64.decode(stored, Base64.NO_WRAP)
      val cipher = Cipher.getInstance("AES/GCM/NoPadding")
      cipher.init(Cipher.DECRYPT_MODE, keystoreKey(), GCMParameterSpec(128, bytes, 0, 12))
      JSONObject(String(cipher.doFinal(bytes, 12, bytes.size - 12), Charsets.UTF_8))
    } catch (err: Exception) {
      null
    }
  }

  /** `nonce (12) || ciphertext || tag (16)`, ChaCha20-Poly1305, `"gitoodo-mobile-v1 push <id>"`. */
  fun open(context: Context, sealed: String): JSONObject? {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.P) return null
    val secret = load(context) ?: return null
    return try {
      val device = secret.getString("device")
      val key = Base64.decode(secret.getString("key"), Base64.URL_SAFE or Base64.NO_PADDING or Base64.NO_WRAP)
      val bytes = Base64.decode(sealed, Base64.URL_SAFE or Base64.NO_PADDING or Base64.NO_WRAP)
      if (key.size != 32 || bytes.size < 28) return null
      val cipher = Cipher.getInstance("ChaCha20-Poly1305")
      cipher.init(Cipher.DECRYPT_MODE, SecretKeySpec(key, "ChaCha20"), IvParameterSpec(bytes, 0, 12))
      cipher.updateAAD("gitoodo-mobile-v1 push $device".toByteArray(Charsets.UTF_8))
      JSONObject(String(cipher.doFinal(bytes, 12, bytes.size - 12), Charsets.UTF_8))
    } catch (err: Exception) {
      null
    }
  }
}
