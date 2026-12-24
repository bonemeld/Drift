package dev.drift.remote

import android.app.Activity
import android.content.Context
import android.graphics.Color
import android.graphics.drawable.ColorDrawable
import androidx.core.content.edit
import androidx.core.view.WindowCompat

fun Context.kept() = getSharedPreferences("drift", Context.MODE_PRIVATE)

/** The page's colours for the bars around it, kept so the next launch starts in them. */
class Look(val background: Int, private val light: Boolean) {
  fun dress(activity: Activity) {
    activity.window.setBackgroundDrawable(ColorDrawable(background))
    WindowCompat.getInsetsController(activity.window, activity.window.decorView).apply {
      isAppearanceLightStatusBars = light
      isAppearanceLightNavigationBars = light
    }
  }

  fun keep(context: Context) = context.kept().edit {
    putInt("background", background)
    putBoolean("light", light)
  }

  companion object {
    /** drift-dark's, until the page says otherwise. */
    fun kept(context: Context) = Look(
      context.kept().getInt("background", Color.rgb(24, 24, 24)),
      context.kept().getBoolean("light", false),
    )
  }
}
