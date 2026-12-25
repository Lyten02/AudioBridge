# Repository Guidelines

## Project Overview
AudioBridge turns an Android phone into the "headphones and microphone" of one or more Windows or Linux PCs:
- PC system audio (WASAPI loopback; on Linux the PipeWire default sink's monitor) → phone → Bluetooth headphones.
- Phone mic → PC virtual microphone (VB-CABLE "CABLE Output"; on Linux AudioBridge's own PipeWire source `audiobridge_mic`).

Transport is iroh QUIC: LAN, hole-punched, relay fallback, and Tailscale IPs included in the pairing. Pairing is a single QR scan (`audiobridge://pair?d=<base64url>`). After that, both sides run in the background and autostart on boot. The phone can be paired with up to 8 PCs at once: audio from all of them is mixed, and the mic goes only to PCs whose apps are actually recording. All UI text is Russian; code, comments and logs are English. `README.md` / `README.ru.md` are the user-facing docs; this file is the developer doc. Public repo: `github.com/Lyten02/AudioBridge` (MIT); `main` is protected, changes go through PRs with the CI in `.github/workflows/ci.yml`.

## Architecture & Data Flow
Full description (data-flow diagram, protocol v4 control, playout, desktop supervisor, the Linux PipeWire engine incl. «Только на телефоне», Android policy): [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md). Read it before touching audio, session, protocol or desktop audio code. Hard rules in short:
- **Real-time:** `push`, `fill`, `Playout::fill` and `Mixer::fill` never allocate, lock or block (`tests/rt_alloc.rs`). Core is platform-neutral: platforms only call `CaptureHandle::push` / `PlayoutHandle::fill` (48 kHz f32 interleaved).
- **Control:** protocol v4 `ControlMsg` frames (v3 peers still work, `proto_v4.rs`); core never applies remote requests, the apps do and report back through setters. `PROTOCOL_VERSION` changes only together with both apps.
- **Status:** `tokio::sync::watch` + `send_if_modified` (notify on change); don't add polling.
- **Desktop:** `service.rs` owns the service lifetime; the Linux engine is one PipeWire main loop driven only by events. Local mute = `linux/audio/local_policy.rs` + `local_streams.rs` (pure, tested) + `local_out.rs` (shell): our own metadata echoes are never taken for the user's choice, and `audiobridge_out` is destroyed only after the restored default and the app links left it.
- **Battery & network:** QUIC keep-alive 5 s / idle timeout 15 s, idle stats every 5 s, `PreferLan` path selector (`iroh` pinned to `1.3.0`), Android dormancy (`session/retry.rs`, `Hub::wake`, `LinkTracker.kt`, `WatchdogReceiver.kt`).

## Key Directories
- `crates/core/src/`
  - `proto.rs`: wire constants, header, control messages.
  - `pairing.rs`: QR payload.
  - `audio/`: `tx`, `rx` (packet queue), `playout` (jitter buffer + decode-on-demand), `mixer`, `codec`, `sim` (test traces).
  - `session/`: `server.rs`, `hub.rs`, `retry.rs` (redial schedule), `path.rs` (path choice), `net.rs` (endpoints, persisted keys, address ranking).
- **UI contract:** [`docs/UI-CONTRACT.md`](docs/UI-CONTRACT.md) is the only interface for windows, panels and `audiobridge ctl`; types and samples in `crates/ui-contract`, served by `desktop/src/ui_api` and `android-native/src/ui_{state,command}.rs`. Change the doc, samples and types together, additively.
- `crates/desktop/src/`: PC tray app. Top-level platform modules are Windows; `linux/` holds their Linux counterparts; `endpoints.rs`, `service.rs`, `shared.rs`, `settings.rs`, `ui.rs` and `icon.rs` are shared.
  - `audio/`: WASAPI loopback/render, devices, demand, `policy.rs` (IPolicyConfig default-device restore).
  - `ui.rs` (eframe), `tray.rs`, `selfinstall.rs`, `autostart.rs`, `instance.rs`, `cable_install.rs`.
  - `linux/audio/`: `mod.rs` (engine), `streams.rs` (loopback + virtual mic), `graph.rs`, `volume.rs`, `oneshot.rs`, `local_policy.rs` + `local_streams.rs` + `local_out.rs` (local mute); `linux/{media,tray,instance,autostart,paths}.rs`, `linux/ui_local_mute.rs` (the window's local-mute row, a child module of `ui.rs`).
  - The window uses the brand gradient (indigo `#5B4BFF` → teal `#19C3D0`, the same as the Android launcher icon) and draws its icons with the painter. It repaints on status changes; the only timer (`request_repaint_after`, 40 ms) drives the level bars while PC audio streams and the window is open. Child widgets placed at an absolute rect use `ui.new_child(..)`: `scope_builder` moves the parent cursor and makes later cards overlap.
  - Close destroys the window, not the service. `WindowState` coalesces show requests while creation is pending; tray UP/DBLCLK/UP must not enqueue multiple windows that open after successive closes. Status repaint never opens a window.
- `crates/android-native/src/`
  - Pure, host-testable: `ui_state.rs` + `ui_command.rs` (UI contract), `status.rs` (statusJson v2 + `NotifyGate`), `controls.rs` (`controlPc` actions), `policy.rs`, `peers.rs`.
  - `android/` (cfg android only): `jni_api.rs`, `engine.rs` (tokio + Hub manager), `controller.rs` (`ab-audio` thread), `aaudio.rs`, `listener.rs`, `logging.rs`.
- `ui/src-tauri/gen/android/app/src/main/java/app/audiobridge/`
  - `NativeBridge.kt` / `StatusListener.kt`: the JNI surface.
  - `BridgeService.kt`: the foreground service. `HeadsetControl.kt`: the media session for headphone buttons; `MediaKeys.kt`: its pure logic (key mapping, target choice), JVM-tested.
  - `BootReceiver.kt`, `WatchdogReceiver.kt` / `WatchdogPolicy.kt`, `LinkTracker.kt`, `MicPromoteActivity.kt`, `AppState.kt` (prefs incl. headset settings, StatusHub), `BridgeStatus.kt` (statusJson parser, `PairedPc`).
  - `MainActivity.kt` hosts the web screen (a Tauri activity) and carries out what needs an activity (`UiHost`: QR scan, permissions, setup steps, deep link); `UiPlugin.kt` (Tauri plugin) joins the page to `UiBridge.kt`.
- `ui/`: the window (Linux) and the screen (Android): one React + TypeScript page in a Tauri shell; no business logic, only the contract. Own lock files and dependencies, outside the Cargo workspace.
  - `src/contract/`: the messages, strict about known fields, tolerant to new ones. `src/link/`: the pipe to the shell (`tauri.ts`) and the stand-in service (`fake.ts`). `src/control/`: state for components, request answers, throttled slider values. `src/ui/`: the approved design; `pc-window` and `phone-screen` lay out the shared components (chosen by `self.kind`). `src/styles/theme.css` holds every color and size.
  - `src-tauri/src/`: the shell, it never looks inside the messages. `lib.rs` has the three commands (`launch_options`, `link_open`, `link_send`) shared with `src/link/tauri.ts`. Linux: `link_linux.rs` (socket, reconnect every 1 s), `launch_linux.rs` (arguments, samples), `window_linux.rs` (app id/class `audiobridge`, single instance over D-Bus `app.audiobridge.ui`, `--pair`). Android: `link_android.rs`.
  - `src-tauri/capabilities/`: the page may only listen for events; add a permission only with a need for it.
- `docs/ARCHITECTURE.md`: the full architecture/data-flow reference and the manual hardware checks.
- `scripts/install-desktop.ps1`: build plus self-install of the desktop app.
- `scripts/package-linux.sh` + `packaging/linux/`: Linux release packaging (per-user `.tar.gz` with `install.sh`, pacman `.pkg.tar.zst`, launcher entry, icon).

## Development Commands
```powershell
cargo test -p audiobridge-core                     # unit tests incl. simulated jitter/power-save/loss/skew traces + real-network integration tests (timing-sensitive)
cargo test -p audiobridge-android                  # host-only pure modules (status/policy/peers)
cargo clippy -p <crate> --all-targets -- -D warnings
cargo build -p audiobridge-desktop --release       # target\release\AudioBridge.exe
powershell -File scripts\install-desktop.ps1 [-SkipBuild] [-NoFirewall]
cargo ndk -t arm64-v8a --platform 26 build --release -p audiobridge-android   # target/aarch64-linux-android/release/libaudiobridge.so (no -o: cargo-ndk 4 would also copy iroh's cdylibs)
cargo ndk -t arm64-v8a --platform 26 clippy -p audiobridge-android --all-targets -- -D warnings   # Android clippy needs cargo-ndk (cc needs NDK clang)
```
- **Linux desktop:** needs the PipeWire dev files (`pkg-config libpipewire-0.3`) and libclang for bindgen. On the netcup runner they are unpacked without root under `~/opt/pipewire-sdk`; `. ~/opt/pipewire-sdk/env.sh` first (it also provides a headless `pipewire`/`wireplumber`/`pw-*`/`wpctl` for smoke tests).
  ```sh
  cargo clippy -p audiobridge-desktop --all-targets -- -D warnings && cargo test -p audiobridge-desktop
  cargo build -p audiobridge-desktop --release && (cd ui && npm ci && npm run tauri build -- --no-bundle) && scripts/package-linux.sh   # target/dist
  ```
- Debug-only isolation: `AUDIOBRIDGE_DEV_DIR=<absolute temp directory>` gives a separate identity, logs and instance mutex/events; seed `settings.json` with `"autostart": false` before testing beside the installed app. Release builds ignore this variable.
- **Web screen** (from `ui/`, Node.js ≥ 22; Linux needs `webkit2gtk-4.1` with headers):
  ```sh
  npm ci && npm run check && npm test
  npm run dev                                      # in a browser: http://127.0.0.1:5183/?fake=state-pc-phone
  npm run tauri build -- --no-bundle               # src-tauri/target/release/audiobridge-ui, one file with the page inside
  src-tauri/target/release/audiobridge-ui --fake state-pc-phone   # a sample of docs/ui-contract or a file, no service needed
  (cd src-tauri && cargo clippy --all-targets -- -D warnings)     # needs dist/ from a build
  ```
  Never ship a plain `cargo build --release` of `src-tauri`: without the Tauri CLI the binary looks for the dev server and stays empty.
- **APK:** from `ui/`, with `ANDROID_HOME` and `NDK_HOME`: `npm run tauri android build -- --apk --target aarch64 [--debug]` → `src-tauri/gen/android/app/build/outputs/apk/universal/`. It builds both libraries: `libaudiobridge.so` (cargo-ndk) and the screen's. After one such build Gradle works alone from `src-tauri/gen/android/` with `-PskipRust`: `:app:testUniversalDebugUnitTest`, `:app:lintUniversalDebug`.
- **Manual E2E without a phone or PC:**
  - Phone emulator against a running PC app: `cargo run -p audiobridge-core --example probe -- <pairing-uri> [--seconds N] [--mic-sine HZ] [--local]`.
  - Fake PC: `cargo run -p audiobridge-core --example local_server -- [--seconds N] [--sine HZ] [--local] [--mic-demand]` (prints `PAIRING_URI=`).
- **Get the PC's pairing URI:** `AudioBridge.exe --print-pairing` (Linux: `audiobridge --print-pairing`), or read `pairing.txt` in the data directory.
- **Device:** `adb install -r ui/src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk`; logs via `adb logcat -s AudioBridge:*`. You can add a PC with `adb shell am start -a android.intent.action.VIEW -d '<pairing-uri>' app.audiobridge`.

## Code Conventions & Common Patterns
- **Errors:** Rust uses `anyhow::Result` + `.context(...)`. Audio paths never panic:
  - encode errors: warn and skip the frame;
  - decode errors: PLC;
  - device errors: reopen with backoff (desktop retries after 2 s; Android 200 ms → 10 s).
- **JNI:** every export is wrapped in `guard()` (`catch_unwind`) and returns a neutral value. Calls before `init` log a warning and do nothing. JNI calls only enqueue `Cmd`s and never block.
- **Threads** have kebab-case names: `audiobridge-tx-*`, `audio-supervisor`, `ab-audio`, `ab-listener`, `ab-rt`. Every `unsafe` block needs a `// SAFETY:` comment.
- **Logging:**
  - Core: `tracing`.
  - Desktop: daily files in `%LOCALAPPDATA%\AudioBridge\logs` (Linux: `~/.local/state/audiobridge/logs`); filter via the `AUDIOBRIDGE_LOG` env var.
  - Android: `tracing` → `log` → logcat tag `AudioBridge`. The filter in `logging.rs` must keep `tracing::span=off`, otherwise span enter/exit lines flood logcat several times per audio frame.
- **Contract coupling:** these pieces change together.
  - The statusJson v2 schema (`android-native/src/status.rs`, incl. the per-PC remote controls `pcMic`, `micDefault`, `pcVolume`, `pcMuted` and `media`) ↔ `BridgeStatus.kt` (which throws on unknown states).
  - Rust JNI symbols ↔ `NativeBridge.kt` ↔ `StatusListener.kt` (native calls `onStatus`, `onRemoteMic`, `onRemoteVolume` by name) ↔ `proguard-rules.pro` keep rules.
  - `controlPc` actions `PC_*` and media codes `MEDIA_*` (`NativeBridge.kt`) ↔ `controls.rs` ↔ `MediaCommand::code` (never renumber).
  - Core `Server` API ↔ `crates/desktop`; core `ControlMsg` ↔ `PROTOCOL_VERSION` (both apps must be updated together).
  - Persisted headset settings keys and `TapAction.pref` values (`AppState.kt`, `MediaKeys.kt`): never rename.
- **Persisted state:**
  - PC: `%APPDATA%\AudioBridge` holds `server.key`, `pairing.secret`, `server.port`, `settings.json` and `pairing.txt`. Writes go through tmp+rename; corrupt files are regenerated. Changing `server.key` or `pairing.secret` breaks every existing pairing.
  - Linux PC: the same files in `~/.config/audiobridge` (`$XDG_CONFIG_HOME`); endpoint ids in `settings.json` are PipeWire node names.
  - Phone: `<filesDir>/audiobridge/client.key`, plus SharedPreferences `audiobridge` (`paired_pcs` JSON list of `{id, name, uri, muted}`, `mic_enabled` (also flipped remotely by a PC), `autostart_done`, `service_enabled` (the global switch, missing = on), headphone buttons: `headset_enabled`, `headset_single_earbud`, `headset_double_tap`, `headset_triple_tap`, `headset_target`).
- **Global switch (phone):** `Prefs.serviceEnabled` (written with `commit`). Off stops `BridgeService` (native `setPeers("[]")` → hub stopped, no notification, no media session); every start path (`MainActivity.startBridge`, `BootReceiver`, a sticky restart in `onStartCommand`) checks `Prefs.shouldRun()`. Pairings and settings stay. It never tells PCs to switch off: they just see the phone offline.
- **Default UDP port:** 47130, falling back to a random port.
- **Screenshots and releases:** the pairing QR contains the PC's secret. Never publish it; promo shots replace it with a QR of the repo URL. GitHub Releases ship `AudioBridge.exe` (the release build) and `AudioBridge.apk` (the `AudioBridge.apk` artifact of a push run on `main`). The APK is signed with the permanent release key on the netcup server: `~/.config/audiobridge/release.jks` with its passwords in `~/.config/audiobridge/keystore.properties` (both `chmod 600`, never commit them), passed to Gradle through `AUDIOBRIDGE_KEYSTORE_PROPS` (set in `~/.config/audiobridge-env.sh` and the runner's `~/runners/audiobridge/.env`); without it the release APK comes out unsigned. A different key can't update an installed app: moving from the old debug-signed APK (≤ 0.4.0) needs one uninstall + reinstall (re-pair the PCs), after that releases update in place. Losing the key means the same again for every user.

## Important Files
- `Cargo.toml`: workspace deps, and profiles you must keep:
  - `crates/opus-sys` builds the vendored libopus with `cc` at `-O2` even in dev builds (no cmake; MSVC / NDK clang, which `ring` already needs);
  - the dev profile is disk-saving (`line-tables-only`, no incremental);
  - release uses thin LTO and strip.
- `crates/core/src/{proto,pairing}.rs`: the wire format. Bump `PROTOCOL_VERSION` / the pairing version on incompatible changes.
- `crates/desktop/src/main.rs`: CLI flags `--background`, `--print-pairing`, `--no-install` (Windows), `--quit` (Linux: asks the running instance to exit, used by `install.sh`). Windows release builds self-install to `%LOCALAPPDATA%\Programs\AudioBridge\AudioBridge.exe`; debug builds run in place. Linux is installed by the package (`/usr/bin/audiobridge`) or `install.sh` (`~/.local/bin/audiobridge`). The window `audiobridge-ui` lies beside the service; `install.sh` removes the Flutter window of 0.5.0 (`~/.local/lib/audiobridge`).
- `ui/src-tauri/gen/android/app/build.gradle.kts`: `buildEngineLib` and `buildScreenLib*` tasks, compile SDK 36, target SDK 35, minSdk 26, arm64-v8a only.
- `ui/src-tauri/gen/android/app/src/main/AndroidManifest.xml`:
  - FGS types `connectedDevice|microphone`;
  - `BootReceiver`: BOOT_COMPLETED, QUICKBOOT_POWERON, MY_PACKAGE_REPLACED;
  - deep link `audiobridge://pair`.

## Runtime/Tooling Preferences
- **Rust:** stable rustc ≥ 1.92 (eframe 0.35). Developed on 1.94.1; there is no `rust-toolchain` file. Don't bump eframe without checking its MSRV.
- **Opus:** vendored native libopus (`crates/opus-sys`, float build, `USE_ALLOCA`) built with `cc`. Keep stack temporaries (`USE_ALLOCA`/`VAR_ARRAYS`): decoding runs inside `PlayoutHandle::fill`, so it must not heap-allocate. Don't switch back to `unsafe-libopus` (its c2rust VLAs allocate on every decode).
- **Android:**
  - NDK r30 (`30.0.16248370`) via cargo-ndk 4.x.
  - Always pass `--platform 26` to cargo-ndk, because AAudio starts at API 26 (cargo-ndk 4 ignores `[package.metadata.ndk]` and defaults to API 21, which fails with `-laaudio`).
  - Use raw `ndk-sys` AAudio; API-28 setters are looked up with `dlsym`. Never enable the `ndk` crate's `api-level-28` feature: the library would fail to load on API 26/27.
  - Input preset `VoiceRecognition`, never `VoiceCommunication`, which forces Bluetooth SCO/HFP and ruins A2DP.
- **Android build:** AGP 9.3.1, Kotlin 2.4.20, Gradle 9.5.0 wrapper, JDK 17 target. Repositories are declared only in `settings.gradle.kts`. An NDK other than r30: `-PndkVersion=<version>`.
- **Android 14/15 FGS rules:**
  - Boot and background starts may use only `connectedDevice`.
  - The `microphone` type is added only from a visible activity or the notification action (a while-in-use exemption). It is then kept whenever RECORD_AUDIO is granted, independent of the user's mic switch, so a PC can switch the mic on remotely in the background. `setMicState(enabled, ready)` reports the switch and whether the type is held; capture needs both. After a reboot the phone reports `mic_ready = false` until the app or the notification action is opened once, and the PC UI says so.
  - HyperOS "Clear all" force-stops unlocked apps, so users must enable Autostart and lock the app in recents.
- **Windows:**
  - Desktop `windows` crate features are listed explicitly; new Win32 APIs need the matching feature added.
  - Mic routing requires VB-CABLE. Installing it can hijack the default playback device; the app detects this and offers a restore.
- **Linux:**
  - Runtime: libpipewire-0.3 (≥ 0.3.49) and WirePlumber (`wpctl`, the `default` metadata, linking); the GUI loads Wayland/X11, xkbcommon and EGL with `dlopen`. The release binary is built on Debian 13 and links only glibc, libgcc and libpipewire.
  - Platform crates are target-specific dependencies (`pipewire`, `ksni`, `zbus`; eframe `wayland`+`x11`). Keep Windows-only code behind `#[cfg(windows)]` so `cargo xwin clippy` and Linux clippy both stay clean.
  - The Tauri window loads `webkit2gtk-4.1`, which runs as three processes (window, network, page); all of them end with the window. With NVIDIA's driver `window_linux.rs` turns WebKit's DMABUF renderer off, see the comment there; `WEBKIT_DISABLE_DMABUF_RENDERER=0` in the environment keeps it.
  - The window has the app id/class `audiobridge` (Hyprland: `windowrule = float, class:^(audiobridge)$`).
  - Keep EGL vsync off on Linux (`glow_options.vsync = false` in `ui.rs`). With vsync, a repaint while the window sits on a hidden workspace blocks the UI thread in the EGL swap (`wl_display_dispatch_queue`) until the window is shown again: compositor pings go unanswered (Hyprland's "not responding" dialog kills with SIGKILL, so no cleanup runs) and SIGTERM/"Выход" cannot finish.
  - Headless smoke without real audio hardware: a private `pipewire` + `wireplumber` with a `support.null-audio-sink` as the default sink; play a tone into it, run `probe --mic-sine 440` against the app, record `pw-record --target audiobridge_mic`. A fake mic made from a null sink must be `Audio/Source/Virtual` (a null sink is an input node; as `Audio/Source` it stalls WirePlumber).
- **Disk:** disk space is tight. Share `target/`, don't create extra target dirs, and don't commit generated paths (`target/`, `ui/dist/`, `ui/node_modules/` and what `ui/src-tauri/gen/android/.gitignore` lists). `Cargo.lock` is committed.

## Testing & QA
- **What's tested:**
  - Core unit tests: proto, pairing, codec, tx gate, rx, the mixer limiter and persisted identity.
  - Playout simulations on a simulated clock (`audio/sim.rs`): jitter, power-save bursts, 2 % loss and ±0.15 % skew. They assert no exact-zero output runs and no skipped content.
  - `tests/rt_alloc.rs`: counts allocations and requires zero inside `push` and `fill`.
  - `crates/core/tests/integration.rs`: a real Server + Hub in-process over `NetOptions::local_only()`, covering both directions plus latency < 60 ms, mixing from two PCs with mic routing, muting PCs on the phone, removing a PC, a wrong secret, reconnect, uplink pacing, remote control in both directions and media commands (only the addressed PC, exactly once, in order; `PcMedia` reaches the phone and is cleared on disconnect). These tests are real-time and timing-sensitive; don't run them under heavy parallel load to judge flakiness.
  - **On-device glitch check:** the phone logs `pc audio glitch: … underruns=… lost=…` and the PC logs `mic glitch: …` whenever counters grow. Compare screen-on vs screen-off with music playing.
  - android-native: host tests for the statusJson v2 schema, `NotifyGate` debounce, `controlPc` mapping, policies and peer parsing.
  - Android: JVM tests `BridgeStatusTest`, `PairedPcTest` and `MediaKeysTest` (key mapping incl. single-earbud, one press = one command, target choice, settings persistence) (`isReturnDefaultValues = false`); there is no instrumented test.
  - Desktop: resampler, persisted service default/roundtrip, show-request coalescing, and service-generation request gating tests.
  - Linux desktop: device summary from the PipeWire graph (configured vs effective default mic, our null sink excluded), local-mute policy on an asynchronous graph simulator (on/off order, `Active` only once configured+effective are ours, 3 s grace and its cancel, own restore/takeover echoes vs manual picks incl. quick OFF→ON / ON→OFF, release waiting for effective + links and its timeout, write resend backoff, restoring the live output seen before the takeover, crash leftover and fallbacks, decisions gated on a complete graph, failed/removed sink, replaced metadata, reconnect), the cascade volume (`capture_gain`: pre-fader scaling, mute, post-fader and `audiobridge_out` at unity; `apply_gain_ramp`: 10 ms ramp, per-frame gain, fast paths), app-stream unpinning (late pins, the two target keys separately, DSP judged by full node props, give-up), the default key by explicit direction (`Audio/Duplex`), linear → cubic volume, MPRIS target choice and command resolution, PRETTY_HOSTNAME parsing, autostart `Exec=` quoting.
- **What's not tested** (WASAPI, PipeWire, AAudio, JNI, the UI, the service): the manual hardware checks are in [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md#manual-checks-on-real-hardware).
- **Clippy:** `-D warnings` is the working bar for all crates. GitHub CI (Windows) runs clippy plus the core lib/rt_alloc, desktop and android-native host tests; the timing-sensitive integration tests and Android/Gradle checks run locally only. Android lint must stay at 0 errors.
