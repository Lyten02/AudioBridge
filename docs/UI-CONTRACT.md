# AudioBridge UI contract v1

One JSON state and one JSON command format for every UI: the web screen in `ui/` (Linux, Android), the Omarchy QML panel, the CLI.
Types and validation: `crates/ui-contract`. Golden samples: [`ui-contract/*.json`](ui-contract/), read and written by its
tests; every UI should parse them in its own tests too.

## Transports

- **Linux:** unix socket `$XDG_RUNTIME_DIR/audiobridge/ui.sock`, directory 0700, socket 0600. JSON Lines (UTF-8, one
  object per line, at most 64 KiB). On connect the service sends `hello`, then `state`; later a new `state` after every
  change, coalesced to at most 20/s (`streams.pcAudio.level` moves only while something is audible). Many clients. A
  client that does not read is dropped and may reconnect; it never blocks audio. A development instance
  (`AUDIOBRIDGE_DEV_DIR`) listens on `<dev dir>/ui.sock` instead.
- **Android:** the Tauri plugin `UiPlugin.kt` inside the app: `open` takes a channel for the lines (the same objects,
  including answers to requests), `send` one request. `UiBridge.kt` is the other end; `MainActivity` implements its
  `UiHost`. Lines flow only while the screen is visible; back on the screen `hello` and `state` come at once. Same
  20/s limit as on Linux; the level moves about 10 times a second.
- **CLI:** `audiobridge ctl state | watch | send '<json>' | set <pc|phone> <key> <value>`. Exit codes: 0 ok, 1 error,
  3 service not running. `set` takes the value as JSON (`40`, `true`, `'{"enabled":…}'`).
- **Windows:** none yet, the built-in window is used.

## Service → UI

```jsonc
{"type":"hello","api":1,"app":"0.5.0","self":"pc"}          // self: pc|phone
{"type":"state", …}                                         // see below
{"type":"ok","re":"<id>"}
{"type":"error","re":"<id>","code":"offline|unsupported|invalid|failed","message":"<English>"}
{"type":"pairing","re":"<id>","uri":"…"}                    // answer to `pairing`; secret, never log it
```

`re` is the request id, or `""` if the request had none that could be read. Unknown message types and unknown keys must
be ignored by a UI: new ones do not bump `api`.

## State

```jsonc
{
  "type": "state",
  "service": true,              // this device's own global switch
  "self": Device,
  "peers": [Device],            // PC: 0..1 phone; phone: every paired PC
  "streams": {
    "pcAudio": {"state": "off|idle|playing|blocked", "level": 0.0},          // sound PC -> phone, level 0..1
    "mic": {"state": "off|waiting|live|blocked",
            "reason": null,     // only with blocked: "phone_app"|"permission"|"no_cable"|"offline"
            "usedBy": ["Discord"]}                                           // apps recording the virtual mic
  },
  "media": null,                // {"playing":true,"app":"","title":"","artist":"","peer":"<id of the PC that plays>"}
  "setup": []                   // phone only, steps still missing: "notifications|microphone|battery|autostart"
}
```

Device:

```jsonc
{
  "id": "", "name": "POCO F5", "kind": "pc|phone", "os": "linux|windows|android", "app": "0.5.0",
  "link": {"state": "connected|connecting|offline|dormant", "path": "lan|tailscale|direct|relay",
           "pingMs": 6, "bufferMs": 49, "kbps": 200},
  "caps": ["audio", "mic"],     // keys a `set` to this device can change right now
  "settings": {}                // only known keys
}
```

- All keys are always present; unknown values are `null` (`os`, `app` of a peer, `path`, `pingMs`, `bufferMs`, `kbps`).
  Only `settings` omits keys. `link` is `null` for `self`. Strings may be empty.
- `os` and `app` of a peer come with protocol 4; for an older peer they are `null`.
- `id` of a peer is stable. `self.id` is `""` while the device has no network identity yet (service off).
- `caps` of `self`: what the local UI can change (for example no `micDefault` without the virtual cable). `caps` of a
  peer is empty while it is not connected. A UI hides or disables keys that are absent.
- `dormant`: the phone stopped searching to save battery; `wake` or a network change resumes.
- A PC keeps showing the last phone as `offline` with empty `caps`; `peers` is empty until a phone connects for the
  first time.
- `streams.pcAudio`: `off` — switched off (service or `audio`), or muted for every PC on the phone; `idle` — on, nothing
  to play or no connection; `blocked` — the PC cannot capture its sound now.
- `streams.mic`: `off` — switched off on either side; `waiting` — ready, no app records it; `blocked` — wanted but
  impossible, see `reason`. `phone_app`: Android does not let the app record right now (it must be opened once).
  A PC cannot tell a missing permission from that and always says `phone_app`; the phone itself says `permission`.
- `streams.mic.usedBy`: only on a PC, always empty on the phone. An app that records through a filter (for example noise
  suppression) is not listed, the filter is.

## Settings

Same keys locally and remotely.

| Device | Key | Value |
|---|---|---|
| pc | `audio` | bool, send the PC sound to the phone |
| pc | `mic` | bool, accept the phone mic |
| pc | `micDefault` | bool, the virtual mic is the default recording device |
| pc | `volume` | integer 0..100 |
| pc | `muted` | bool |
| pc | `phoneOnly` | bool, Linux only: the PC speakers stay silent |
| pc | `autostart` | bool |
| phone | `mic` | bool |
| phone | `volume` | integer 0..100 |
| phone | `muted` | bool, **seen from a PC**: this PC's sound is muted on the phone |
| phone | `mutedPcs` | list of PC ids, **`self` on the phone only**: the same setting for all paired PCs |
| phone | `headset` | `{"enabled":bool,"single":bool,"double":A,"triple":A,"target":null or "<pc id>"}`, always whole |
| phone | `micReady` | bool, read-only |
| phone | `batteryPaused` | optional bool, read-only on self. True when the service stopped after five minutes on battery. Charging resumes it. Switching on manually overrides this until the next charge. |

`muted` of a phone is absent on a v3 link.

`A` = `play_pause`, `next`, `previous`, `volume_up`, `volume_down`, `none`.

## UI → service

```jsonc
{"id":"7","cmd":"set","target":"<device id>|self","key":"volume","value":40}
{"id":"8","cmd":"service","on":false}                       // own global switch only, never remote
{"id":"9","cmd":"media","target":"<pc id>|self","action":"play|pause|playPause|next|previous"}
{"id":"10","cmd":"pairing"}                                 // PC
{"id":"15","cmd":"quit"}                                    // PC
{"id":"11","cmd":"unpair","target":"<pc id>"}               // phone, as are the rest
{"id":"12","cmd":"wake"}
{"id":"13","cmd":"setup","step":"battery"}
{"id":"14","cmd":"scan"}
```

`id` is a string chosen by the UI. A `set` is applied by the owner of the setting. `ok` means accepted, the truth is the
next `state`. Errors: `offline` — the target is not connected; `unsupported` — no such command or key on this device
(or the peer runs an older version); `invalid` — bad JSON, value or unknown target; `failed` — accepted but could not be
carried out. Commands of the other kind of device answer `unsupported`.

On the phone `mic` without the permission opens the system dialog and answers `ok`. `setup` with `autostart` opens the
vendor's settings and counts the step as done, because Android does not tell whether it was switched on.

## Wire protocol (phone ↔ PC)

`PROTOCOL_VERSION` 4 adds remote `phoneOnly`/`autostart` (PC) and `muted`/`headset` (phone), reports of them, and the
peer's system and app version. A v4 PC serves v3 phones. A v4 phone falls back to v3 for a PC that rejects v4 and
remembers it for that PC until the next successful v4. On a v3 link `caps` lacks the new keys. Pairing data and keys do
not depend on the version.
