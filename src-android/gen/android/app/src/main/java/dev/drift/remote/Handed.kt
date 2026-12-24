package dev.drift.remote

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.OpenableColumns
import android.util.Base64
import android.widget.Toast
import androidx.core.content.IntentCompat
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import kotlin.concurrent.thread

/** What the app is opened with: a notification's conversation, or what another app shared. */
object Handed {
  const val SESSION = "session"
  private const val LARGEST = 32 * 1024 * 1024

  fun take(context: Context, intent: Intent) {
    intent.getStringExtra(SESSION)?.let {
      Events.tell("handed", JSObject().put(SESSION, it).put("files", JSArray()))
      return
    }
    val shared = when (intent.action) {
      Intent.ACTION_SEND -> listOfNotNull(
        IntentCompat.getParcelableExtra(intent, Intent.EXTRA_STREAM, Uri::class.java),
      )
      Intent.ACTION_SEND_MULTIPLE ->
        IntentCompat.getParcelableArrayListExtra(intent, Intent.EXTRA_STREAM, Uri::class.java).orEmpty()
      else -> return
    }
    val text = intent.getStringExtra(Intent.EXTRA_TEXT)
    val app = context.applicationContext
    thread {
      val files = JSArray()
      var room = LARGEST
      for (uri in shared) {
        val bytes = runCatching { read(app, uri, room) }.getOrNull()
        if (bytes == null) {
          context.mainExecutor.execute { Toast.makeText(app, R.string.not_shared, Toast.LENGTH_LONG).show() }
          continue
        }
        room -= bytes.size
        files.put(JSObject().put("name", name(app, uri)).put("data", Base64.encodeToString(bytes, Base64.NO_WRAP)))
      }
      if (text != null || files.length() > 0) {
        Events.tell("handed", JSObject().put("text", text).put("files", files))
      }
    }
  }

  /** The file's bytes; none when there are more than `room`. */
  private fun read(context: Context, uri: Uri, room: Int): ByteArray? =
    context.contentResolver.openInputStream(uri)?.use { it.readNBytesUpTo(room + 1) }?.takeIf { it.size <= room }

  private fun java.io.InputStream.readNBytesUpTo(most: Int): ByteArray {
    val out = java.io.ByteArrayOutputStream()
    val buffer = ByteArray(64 * 1024)
    while (out.size() < most) {
      val read = read(buffer, 0, minOf(buffer.size, most - out.size()))
      if (read < 0) break
      out.write(buffer, 0, read)
    }
    return out.toByteArray()
  }

  private fun name(context: Context, uri: Uri): String =
    context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use {
      if (it.moveToFirst()) it.getString(0) else null
    } ?: uri.lastPathSegment ?: "file"
}
