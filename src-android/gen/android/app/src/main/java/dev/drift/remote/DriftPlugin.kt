package dev.drift.remote

import android.Manifest
import android.annotation.SuppressLint
import android.app.Activity
import android.content.ClipboardManager
import android.content.Intent
import android.graphics.Color
import android.net.Uri
import android.os.Build
import android.os.PowerManager
import android.provider.Settings
import app.tauri.PermissionState
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.Permission
import app.tauri.annotation.PermissionCallback
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Channel
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.security.GeneralSecurityException

@InvokeArg
class ListenArgs {
  lateinit var events: Channel
}

@InvokeArg
class NoticeArgs {
  lateinit var tag: String
  lateinit var title: String
  lateinit var body: String
  lateinit var session: String
  var answers: List<String>? = null
}

@InvokeArg
class TagArgs {
  lateinit var tag: String
}

@InvokeArg
class StayArgs {
  var label: String? = null
}

@InvokeArg
class LockArgs {
  var on: Boolean = false
}

@InvokeArg
class LookArgs {
  lateinit var background: String
  var light: Boolean = false
}

@InvokeArg
class SecretArgs {
  lateinit var text: String
}

/** What Rust asks of Android. */
@TauriPlugin(permissions = [Permission(strings = [Manifest.permission.POST_NOTIFICATIONS], alias = "notices")])
class DriftPlugin(private val activity: Activity) : Plugin(activity) {
  /** The name the user gave this phone in its settings, else its model. */
  @Command
  fun deviceName(invoke: Invoke) {
    val named = Settings.Global.getString(activity.contentResolver, "device_name")
    invoke.resolve(JSObject().put("name", named?.takeIf { it.isNotBlank() } ?: Build.MODEL))
  }

  @Command
  fun listen(invoke: Invoke) {
    Events.listen(invoke.parseArgs(ListenArgs::class.java).events)
    invoke.resolve()
  }

  @Command
  fun notice(invoke: Invoke) {
    Notices.show(activity, invoke.parseArgs(NoticeArgs::class.java))
    invoke.resolve()
  }

  @Command
  fun withdraw(invoke: Invoke) {
    Notices.withdraw(activity, invoke.parseArgs(TagArgs::class.java).tag)
    invoke.resolve()
  }

  /** Stays awake out of sight from now on, or stops; answers whether it may tell the user anything there. */
  @Command
  fun stay(invoke: Invoke) {
    if (invoke.parseArgs(StayArgs::class.java).label == null) {
      Watching.set(activity, null)
      invoke.resolve(JSObject().put("on", false))
    } else if (Build.VERSION.SDK_INT < 33 || getPermissionState("notices") == PermissionState.GRANTED) {
      staying(invoke)
    } else {
      requestPermissionForAlias("notices", invoke, "asked")
    }
  }

  @PermissionCallback
  fun asked(invoke: Invoke) {
    when (getPermissionState("notices")) {
      PermissionState.GRANTED -> staying(invoke)
      else -> invoke.resolve(JSObject().put("on", false))
    }
  }

  private fun staying(invoke: Invoke) {
    if (!Watching.isOn(activity)) outlastDoze()
    Watching.set(activity, invoke.parseArgs(StayArgs::class.java).label)
    invoke.resolve(JSObject().put("on", true))
  }

  /** A phone lying still cuts off the network of every app it may not leave awake. */
  @SuppressLint("BatteryLife")
  private fun outlastDoze() {
    if (activity.getSystemService(PowerManager::class.java).isIgnoringBatteryOptimizations(activity.packageName)) return
    val app = Uri.fromParts("package", activity.packageName, null)
    activity.startActivity(Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, app))
  }

  @Command
  fun locks(invoke: Invoke) {
    val on = if (Lock.isPossible(activity)) Lock.isOn(activity) else null
    invoke.resolve(JSObject().put("on", on))
  }

  @Command
  fun setLock(invoke: Invoke) {
    Lock.set(activity, invoke.parseArgs(LockArgs::class.java).on)
    invoke.resolve()
  }

  @Command
  fun seal(invoke: Invoke) = answer(invoke, Secrets::seal)

  @Command
  fun open(invoke: Invoke) = answer(invoke, Secrets::open)

  private fun answer(invoke: Invoke, act: (String) -> String) {
    try {
      invoke.resolve(JSObject().put("text", act(invoke.parseArgs(SecretArgs::class.java).text)))
    } catch (error: GeneralSecurityException) {
      invoke.reject(error.toString())
    }
  }

  /** The text to paste, which the web view keeps from its page. */
  @Command
  fun clipboard(invoke: Invoke) {
    val clip = activity.getSystemService(ClipboardManager::class.java).primaryClip
    val text = clip?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.coerceToText(activity)
    invoke.resolve(JSObject().put("text", text?.toString()))
  }

  @Command
  fun dress(invoke: Invoke) {
    val args = invoke.parseArgs(LookArgs::class.java)
    val look = Look(Color.parseColor(args.background), args.light)
    look.keep(activity)
    activity.runOnUiThread { look.dress(activity) }
    invoke.resolve()
  }
}
