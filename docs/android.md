# Drift for Android

An Android app that drives the Drift running on your PCs, at home or away: conversations, prompts,
approvals and settings, with no certificate warning and with phone features a browser cannot offer.
It does not control the PC's screen or input. The browser version at `/companion` stays, behind its
own switch (`docs/remote.md`), for a device without the app.

## Decisions

- **Platform.** Android 8 (API 26) and up. Name "Drift", package `dev.drift.remote`, the desktop's
  icon. iOS is out until there is a Mac to build it on.
- **Shape.** A Tauri app in `src-android/` that bundles Drift's own GPUI window, built for the
  browser (`docs/gpui-prototype.md`), and none of the engine. Every request to a PC goes through Rust, which pins that PC's Remote Access certificate
  authority, so the WebView never makes a TLS connection and can never show a warning.
- **Shared code.** `crates/drift-pairing` holds what the PC and the app must agree on: discovery,
  the matching code and the remote API version. It has no engine in it.
- **Reach.** The same network, Tailscale (the authority's name constraints already cover
  100.64/10), and from anywhere through OpenTunnel when the PC turns on **Reach from anywhere**. The
  app pins the tunnel certificate's key, so the relay cannot stand in for the PC.
- **PCs.** One app holds several PCs. A PC is identified by its authority fingerprint; its
  addresses (LAN, Tailscale) and its tunnel are only where to look for it, and each connection
  refreshes them from what the PC reports.
- **Linking.** The phone finds PCs on its network, or takes a typed address, and asks one to
  connect; the PC's user accepts after checking that both screens show the same six-digit code
  (`docs/remote.md`). It replaced scanning a QR code with a one-time ticket in 2.6: asking needs no
  camera, works the same from a desktop, and the code keeps first use as safe as the pinned
  authority the QR code carried.
- **Versions.** The PC reports a remote API version; the app refuses a different major version and
  says which side to update. The PC and the app are released together.
- **Security on the phone.** The device token is kept in the app's private storage, sealed with a key
  that never leaves the Android Keystore (`Secrets.kt`). Opening the app after 5 minutes in the background asks for the fingerprint, face
  or PIN (on by default).
- **Unreachable PC.** The last conversations stay readable under a reconnecting banner; nothing can
  be sent and nothing is queued.
- **Layout.** The desktop's own views around the conversation (`crates/drift-gpui/src/phone.rs`): the sidebar is a
  drawer a finger draws in from anywhere on it (`drawer.rs`), choices come up as sheets that are pulled down to close,
  and a panel fills the window.
- **Phone extras.** Dictation (recorded on the phone, transcribed by the PC's local model), a share
  target into a chosen conversation, camera and gallery attachments, cues when a turn ends or asks
  something, and Wake-on-LAN on the same network.
- **Background.** An opt-in foreground service keeps the connection and notifies when a turn ends
  or asks a permission or question. Off by default; no Firebase.
- **Shipping.** CI builds a signed APK for each GitHub release and the app offers new releases.
  During development, builds go to the phone over wireless `adb`.

## Phases

1. **The desktop side.** Linking (first a QR code with a one-time ticket, since 2.6 asking to
   connect), the remote API version and computer name in `/auth/options`, every reachable address,
   the LAN adapter's MAC and the tunnel.
2. **The Android shell.** The crate, the pinned-TLS proxy the UI's engine client and RPC go
   through, the PC list, linking, and reaching a PC from anywhere through its tunnel. Usable on a
   phone from here.
3. **Native polish.** Back gesture, safe areas, keyboard, biometric lock, the offline banner.
4. **Phone extras.** Dictation, share target, camera and gallery, cues, Wake-on-LAN.
5. **Background and shipping.** The notification service, then CI signing, release APKs and the
   update prompt.

## Linking

The computers page broadcasts `drift-discover/1` on UDP `41718` and lists the PCs that answer
(`nearby.rs`), or takes a typed address or name. Picking one asks it to connect (`pc::ask`): the
app trusts the authority the PC shows on first use, exchanges secrets with it in the order that
keeps the six-digit code honest, and shows the code while the PC's user decides (`pc::answer`).
Accepted, it saves the PC by that authority, with the session token, and the addresses, tunnel and
MAC the PC reports. The protocol is in `docs/remote.md`.

## How the app works

```text
WebView  --http-->  proxy on 127.0.0.1:<random>  --https, PC's authority pinned-->  PC gateway :41718
                                                  \--https, tunnel key pinned-->  OpenTunnel  -->  PC gateway
         /app, /app/computers, /assets/*   the bundled page
         /app/api/*                        the app's own: PCs, linking, storage, and the phone's duties
         /engine/*, /api/*, /auth/me|logout  passed to the chosen PC with this phone's session
```

- `src-android/` is a Tauri app with no IPC; the proxy, the PC list, linking and pinned TLS are
  `crates/drift-remote-client`, which the desktop uses to drive another computer the same way
  (`docs/remote.md`). The app adds only the bundled UI and `DriftPlugin.kt`. The WebView opens
  `http://127.0.0.1:<port>/app/enter?secret=<launch secret>`, which sets an `HttpOnly`,
  `SameSite=Strict` cookie. Every other request needs that cookie and the exact `Host`, so other
  apps on the phone and web pages that resolve a name to 127.0.0.1 cannot use the proxy. Loopback
  is a secure context, so the microphone and clipboard work without TLS.
- `/app` is Drift's window and `/app/computers` the page that finds, links and forgets PCs
  (`src/computers.rs`, `src/web/computers.rs`); both are the one WebAssembly page, which reads its
  path. A signed-out device goes to `/app/computers`, and Remote Access in the settings offers
  **Switch computer**.
- The page's preferences live in `ui-storage.json` in the app's private storage. The WebView keeps
  `localStorage` per origin, and the proxy's port, part of that origin, changes every launch, so
  `/app` is served with `/app/api/storage.js` first in `<head>`, which puts the saved values back
  before the page reads them, and the page sends its changes to `PUT /app/api/storage`.
- The manifest declares `RECORD_AUDIO`: the WebView's microphone prompt is only granted for a
  permission the app itself has, so dictation could not start without it.
- Each request to a PC goes through `tls::client`, which trusts one thing. On a network that is the
  authority met when the PC was linked, and the leaf must be issued by it for the address connected to. Through
  the tunnel it is a certificate that chains to Mozilla's roots (`webpki-root-certs`), is valid for
  the tunnel's name, and carries the pinned key. The event WebSocket is passed through as an HTTP
  upgrade, so the PC answers the WebView's own handshake.
- Linked PCs are `computers.json` in the app's private storage: the authority fingerprint, every
  known address (the last that answered first), the port, the MAC, the tunnel and its key, and the
  device token. Opening the app reconnects to the last PC used, trying every address and the tunnel
  at once and preferring the network; it then reads `reach` from `GET /auth/me` and keeps the PC's
  current addresses and tunnel, over a connection that already trusted the PC. When nothing
  answers, or the PC signed the phone out, the computers page says why, and tells a PC without a
  tunnel how to reach it from anywhere. A request that cannot reach the PC drops the connection, and
  the next one looks for the PC again, so a page left open while the phone slept or moved from
  Wi-Fi to mobile data recovers by itself, through the tunnel.

## What the phone gives the page

The page and the phone's own side meet in `/app/api` (`drift-remote-client/src/proxy/api.rs`), and `src-android/src/native.rs`
passes both ways between it and the Kotlin in `gen/android/app/src/main/java/dev/drift/remote/`.

- **Edges.** `MainActivity.kt` draws edge to edge and pads the WebView by the bars, a cutout and the
  keyboard. The page says what colour is at its own edge whenever that changes (`/look`), and
  `Look.kt` paints the bars in it and keeps it, so the next start opens in the right colour.
- **Back.** The activity asks the page (`window.driftBack`), which closes the last thing opened over
  the list of conversations, a menu included. With nothing left to close the app goes to the back.
- **The keyboard.** It stays down until something is typed into: at the start, on return to the app,
  and after a menu closes. Once the user puts it away, the box typed into lets go of the focus.
- **Notifications.** Off until **Notify me when Drift is in the background** is turned on, which also
  turns on every kind when none was. While the app is out of sight `proxy/watch.rs` holds the PC's
  event socket, asking for only the events an alert can come from (`/events?alerts=true`), and
  `Watching.kt` keeps the app alive as a foreground service. What is worth telling is decided by the
  desktop's own rules (`drift-types/src/alert.rs`), in words the page hands over, as only it has the
  translations. A permission's notification has **Allow** and **Deny**; one answered elsewhere goes
  away; tapping one opens its conversation. The watch reconnects by itself, waiting longer after each
  failure, up to five minutes.
- **Sharing.** Text and files another app shares wait over the list of conversations until one is
  chosen (`Handed.kt`, `src/shared.rs`), up to 32 MB together.
- **The lock.** After five minutes away `Lock.kt` covers the window and hides the page until the user
  shows a fingerprint, a face or the PIN. It is on wherever the phone has one of them, with a switch
  under Remote Access, and keeps the app out of the recent apps' previews.

## Building

The Gradle project is `src-android/gen/android`, generated by `tauri android init` and kept in the
repository; Drift's icons replace the generated ones, and its `BuildTask.kt` calls the Tauri CLI
through `bun x`. With the Android SDK, NDK 28 (`NDK_HOME`) and JDK 21:

```bash
cd src-android
bunx tauri android build --debug --apk --target aarch64
adb install -r gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk
```

The build runs `bun scripts/web-app.ts` first and embeds its result, `crates/drift-gpui/web/dist`.

`bun run phone` installs that APK on a phone over USB or wireless debugging, opens it and exits (`--build`
builds it first; `--replace` uninstalls an app signed with another key first, which loses its data).
A phone already connected, by USB cable or the network, is used; the last wireless phone's address is kept, and its wireless debugging port
is found by trying its ports, since phones rarely answer mDNS for it. Otherwise the script writes a
QR code page for the phone's Wireless debugging > Pair device with QR code and pairs with the phone
that scans it, finding it over mDNS on every network adapter: `adb`'s own discovery sends only out
of the lowest-metric adapter, which on a PC with a VPN or a Hyper-V switch is not the LAN, so pairing
hangs on "Pairing device".
