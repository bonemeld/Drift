package dev.drift.remote

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE
import android.net.Uri
import android.os.Build
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import androidx.core.content.edit
import app.tauri.plugin.JSObject

/** Keeps the app awake out of sight, so the Rust side can go on listening to the computer. */
class Watching : Service() {
  override fun onBind(intent: Intent?) = null

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    val label = kept().getString(LABEL, null)
    val shown = Notices.of(this, Notices.QUIET).setContentTitle(label).setOngoing(true).setSilent(true).build()
    val type = if (Build.VERSION.SDK_INT >= 29) FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE else 0
    // Even to stop at once, a service started for the foreground has to go there first.
    ServiceCompat.startForeground(this, ID, shown, type)
    if (intent?.action == STOP || label == null) {
      ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
      stopSelf()
    }
    return START_NOT_STICKY
  }

  companion object {
    private const val LABEL = "watching"
    private const val STOP = "stop"
    private const val ID = 1
    private var started = false

    fun start(context: Context) {
      if (!isOn(context)) return
      ContextCompat.startForegroundService(context, Intent(context, Watching::class.java))
      started = true
    }

    fun stop(context: Context) {
      if (!started) return
      ContextCompat.startForegroundService(context, Intent(context, Watching::class.java).setAction(STOP))
      started = false
    }

    fun isOn(context: Context) = context.kept().contains(LABEL)

    fun set(context: Context, label: String?) = context.kept().edit { putString(LABEL, label) }
  }
}

/** Drift's notifications. */
object Notices {
  const val QUIET = "watching"
  private const val ALERTS = "alerts"

  fun of(context: Context, channel: String): NotificationCompat.Builder {
    val (name, importance) = when (channel) {
      QUIET -> R.string.channel_watching to NotificationManager.IMPORTANCE_LOW
      else -> R.string.channel_alerts to NotificationManager.IMPORTANCE_HIGH
    }
    context.getSystemService(NotificationManager::class.java)
      .createNotificationChannel(NotificationChannel(channel, context.getString(name), importance))
    return NotificationCompat.Builder(context, channel)
      .setSmallIcon(R.drawable.ic_notice)
      .setContentIntent(opening(context, null))
  }

  /** Opens the app, at a conversation. */
  private fun opening(context: Context, session: String?): PendingIntent {
    val open = Intent(context, MainActivity::class.java)
      .setData(session?.let { Uri.fromParts("drift", it, null) })
      .putExtra(Handed.SESSION, session)
    return PendingIntent.getActivity(context, 0, open, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
  }

  fun show(context: Context, notice: NoticeArgs) {
    val built = of(context, ALERTS)
      .setContentTitle(notice.title)
      .setContentText(notice.body)
      .setStyle(NotificationCompat.BigTextStyle().bigText(notice.body))
      .setContentIntent(opening(context, notice.session))
      .setAutoCancel(true)
      .setCategory(Notification.CATEGORY_MESSAGE)
    notice.answers?.let { (allow, deny) ->
      built.addAction(answering(context, notice.tag, allow, true)).addAction(answering(context, notice.tag, deny, false))
    }
    context.getSystemService(NotificationManager::class.java).notify(notice.tag, 0, built.build())
  }

  /** The button that answers permission `tag`; on a locked phone it asks to be unlocked first. */
  private fun answering(context: Context, tag: String, label: String, allow: Boolean): NotificationCompat.Action {
    val answer = Intent(context, Answer::class.java).setData(Uri.fromParts("drift", tag, "$allow"))
    val sent = PendingIntent.getBroadcast(context, 0, answer, PendingIntent.FLAG_IMMUTABLE)
    return NotificationCompat.Action.Builder(0, label, sent).setAuthenticationRequired(true).build()
  }

  fun withdraw(context: Context, tag: String) =
    context.getSystemService(NotificationManager::class.java).cancel(tag, 0)
}

/** Allow or Deny was pressed on a notification. */
class Answer : BroadcastReceiver() {
  override fun onReceive(context: Context, intent: Intent) {
    val about = intent.data ?: return
    val tag = about.schemeSpecificPart
    Notices.withdraw(context, tag)
    Events.tell("answered", JSObject().put("tag", tag).put("allow", about.fragment == "true"))
  }
}
