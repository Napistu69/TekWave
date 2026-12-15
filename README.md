# TekWave

**A free, offline multitrack audio editor for Windows.** Record your voice, cut and arrange podcast or
music clips, clean them up, and export a finished file. Everything happens on your own computer: no
account, no cloud, no tracking. MIT licensed.

Part of the TekTribe open-source tools · [overseer.ae](https://overseer.ae)


![TekWave 0.2.0 equalizer in the Ember theme, 4K Windows screen](docs/screenshots/tekwave-0.2.0-ember-effects-eq.png)

![TekWave 0.2.0 equalizer in the Jungle theme](docs/screenshots/tekwave-0.2.0-jungle-effects-eq.png)

## What it does

- **Record** from any microphone onto a track. Takes are saved to disk while you record, so a crash
  never loses one.
- **Edit** on a timeline with as many tracks as you like: move, trim, split, delete, duplicate, fade,
  change clip volume, add markers. Every change can be undone.
- **Mix**: volume, pan, mute and solo per track, a 3-band EQ per track and on the master.
- **Clean up**: make a clip -16 LUFS (podcast), -14 LUFS (streaming), -23 LUFS (broadcast) or -1 dB peak,
  reverse it, silence it, or fade it.
- **See** your sound as a waveform or a spectrogram (frequencies over time), sharp on 4K screens.
- **Export** WAV or FLAC, or MP3 / Opus / Ogg / M4A if FFmpeg is installed, with an optional loudness target.

## Install

Download from the [releases page](https://github.com/Napistu69/TekWave/releases):

- `TekWave_0.2.1_x64-setup.exe`: the installer. Later versions install over it and keep your shortcuts.
- `TekWave-0.2.1-windows-portable.zip`: no install. Unzip anywhere and run `TekWave.exe`.
- `TekWave-0.2.1-SHA256SUMS.txt`: checksums to confirm your download is intact.

Optional: for MP3, Opus, Ogg and M4A export, install [FFmpeg](https://ffmpeg.org/download.html). TekWave
finds it next to TekWave.exe or on your PATH, or you can set its path in Settings.

## Use

1. Click **Try the demo** to explore, or **Import audio** (or drop files on the window).
2. Click a clip to select it (Shift+click for more). Drag it to move it; drag its edges to trim; drag the
   small handles on its top corners to fade.
3. To record, click the microphone button on a track to arm it, then press **R**. Press **R** again to stop.
4. Pick a track to adjust its EQ on the right. Measure the whole mix's loudness with the LUFS button.
5. **Export mixdown** (Ctrl+E) and choose a format and loudness.
6. **Save** (Ctrl+S): pick a name ending in `.tekwave` for a project folder, or `.zip` for a single file.

## Keyboard shortcuts

| Key | Does |
|---|---|
| Space | Play / pause |
| R | Record / stop recording |
| L | Loop on / off (drag across the ruler to set the loop) |
| S | Split at the playhead |
| Del | Delete selected clips (Shift+Del closes the gap) |
| Ctrl+D | Duplicate |
| + / - / Ctrl+wheel | Zoom in / out |
| F | Fit the whole project |
| M | Add a marker (double-click a marker to remove it) |
| Ctrl+Z / Ctrl+Y | Undo / redo |
| Ctrl+N / Ctrl+O / Ctrl+S / Ctrl+Shift+S | New / open / save / save as |
| Ctrl+I / Ctrl+E | Import audio / export mixdown |
| Home / Ctrl+A / Esc | Playhead to start / select all / clear selection |

## The open .tekwave format

A project is an ordinary folder:

```
My Show.tekwave/
  project.json      tracks, clips, fades, effects, markers (plain, readable JSON)
  audio/            the audio files, untouched originals plus any processed copies
  recordings/       takes in progress
```

Edits never change your audio files; they only change `project.json`. Effects such as Reverse write a new
file and leave the original. Unknown fields are kept, so future versions and other tools can read and add
to the same project. A `.zip` of that folder works too.

## Privacy

TekWave makes no network connections. There is no telemetry, no account and no automatic update check.
If you switch on "Check for updates" in Settings, About shows a button that opens the releases page in
your browser; TekWave itself still never goes online. The only links it can open are its GitHub page,
overseer.ae and the FFmpeg download page.

## Self-check

Run `TekWave.exe --diagnose` (or About, Run self-check). It tests project saving, edits and undo, the
mixer, WAV/FLAC, loudness, EQ, waveform and spectrogram, FFmpeg safety, that no network code is built in,
and the window settings, and saves a report to `%TEMP%\tekwave-diagnose.txt`.

The portable zip also has `tekwave-cli.exe`, a command-line tool: `tekwave render`, `tekwave info`,
`tekwave demo`, `tekwave diagnose`.

## Build from source

Needs Rust (stable), Node.js 22 and, on Linux, `libwebkit2gtk-4.1-dev libasound2-dev`.

```
npm ci
npm test && cargo test --workspace
npx tauri build --bundles nsis
```

Licence checks: `npm run license-audit` and `cargo deny check licenses`.

## Licence

MIT. See [LICENSE](LICENSE), [NOTICE](NOTICE) and [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
