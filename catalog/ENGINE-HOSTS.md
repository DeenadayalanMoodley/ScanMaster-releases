# Speech engines that run as their own program

An add-on in `catalog.json` with an `engine` entry is a speech engine program. ScanMaster lists it
in Speech Settings once it is installed, with no new ScanMaster release.

```json
{
  "id": "my-engine",
  "name": "My Engine",
  "category": "engine-host",
  "description": "...",
  "root_dir": "speech/my-engine",
  "files": [ { "path": "my-host.exe", "url": "https://...", "sha256": "..." } ],
  "size_bytes": 1234,
  "engine": { "protocol": 1, "exe": "my-host.exe", "args": ["--models", "{dir}\\models"] }
}
```

`{dir}` is the add-on's folder. ScanMaster adds `--pipe <name>` after the arguments, starts the
program hidden when it is first needed, keeps it running, and ends it when ScanMaster ends (or before
the add-on is installed again or removed). The engine id in settings is `host:<add-on id>`.

## Protocol 1 (named pipe `\\.\pipe\<name>`, one request per connection)

Request: one line ending in a line feed. Answer: frames `u8 tag, u32 length (little endian), payload`.

| Request | Answer |
| --- | --- |
| `LIST` | `VOICE` (tag 1) frames, payload `id TAB name TAB locale TAB gender`; then `DONE` (3) |
| `SPEAK TAB voice TAB rate TAB pitch TAB volume TAB text` | `AUDIO` (2) frames; optional `WORDS` (6); then `DONE` (3) |
| `OPTIONS` (optional) | `OPTION` (8) frames, then `DONE` |
| `SET TAB id TAB value` (optional) | `DONE`, or `ERROR` |

- Text is escaped: `\\`, `\t`, `\n`, `\r`.
- `OPTION` payload: `id TAB label TAB check|choice|capability TAB default TAB value=label|value=label` (`scanmaster_core::engine_options`). ScanMaster builds Plugin Manager > Engine settings from them, keeps the choices, and sends those that differ from the default with `SET` after starting the program. A program without settings may answer `OPTIONS` with `ERROR`.
- A program that offers the capability `native-pitch` is sent the speech pitch (-50..50) as `pitch`, and ScanMaster does not shift its audio.
- `rate` is a percentage: 50 + 15 × ScanMaster's rate (−10..10), so 0 is 50, the range −100..200. `pitch` is 0 and `volume` 100 today; ScanMaster applies pitch and volume to the audio itself.
- `AUDIO` is 16-bit little-endian mono. Its sample rate is 24 000 Hz unless a `FORMAT` (tag 7) frame comes first, whose payload is the rate as decimal text (Piper voices and Supertonic are not 24 000 Hz).
- `WORDS` payload: lines `audio-ms TAB utf16-offset-in-text`. Without it ScanMaster estimates word positions.
- Any failure: an `ERROR` (4) frame whose payload is the message shown to the user.
- Flush the pipe before disconnecting, or the end of the answer is lost.

`examples/mock_engine_host.rs` in `rust/scanmaster-app` is a complete minimal host. The Kokoro, Piper and Supertonic programs (`rust/scanmaster-speech-hosts`) take `--models <the add-on folder>` (and Kokoro `--espeak <the Piper folder>`) and share one server (`server.rs`) whose `Engine` trait is the whole of what an engine has to do.
