package dev.drift.remote

import app.tauri.plugin.Channel
import app.tauri.plugin.JSObject

/** What Android tells the Rust side, kept until it listens. */
object Events {
  private var listener: Channel? = null
  private val waiting = mutableListOf<JSObject>()

  @Synchronized
  fun tell(kind: String, about: JSObject = JSObject()) {
    about.put("kind", kind)
    listener?.send(about) ?: waiting.add(about)
  }

  @Synchronized
  fun listen(channel: Channel) {
    listener = channel
    waiting.forEach(channel::send)
    waiting.clear()
  }
}
