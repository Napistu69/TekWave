# Changelog

TekWave uses semantic versioning (major.minor.patch).

## Unreleased (proposed 0.2.1)
- The release step skips quietly when the release already exists. README screenshots (Ember and Jungle equalizer, 4K).
- Jungle theme accent changed to #55FF00 (was #005500); other Jungle colours unchanged.

## 0.2.0 (2026-12-14)

Shaping the sound: effects, cleaning up speech, and export choices.

- Effects on every track and the master, in any order, each with on/off and bypass:
  - Parametric EQ (bell, shelves, high- and low-pass, notch, band-pass) and graphic EQ (10 or 31 bands),
    with factory presets including vinyl (RIAA) and tape curves, accurate to within 0.1 dB.
  - Noise gate / expander: silences the hiss between phrases.
  - Compressor: evens out loud and quiet parts. It can listen through a bass filter (so drums don't make
    everything pump) or to another track: put it on the music and point it at the voice, and the music
    dips whenever someone talks.
  - Limiter: a ceiling nothing goes over, including the peaks between samples.
  - A gain-reduction meter shows how far these are turning the sound down while it plays.
- Cleaning up speech (each makes a new audio file; the original stays and Undo works):
  - Reduce noise: removes steady background noise behind voices.
  - Shorten pauses: trims long silences. Later clips on the track move up so no gap is left
    (switch this off with "Close the gap"; the choice is saved in Settings).
  - Auto duck: lowers music by 12 dB wherever a voice track is talking, easing in and out.
  - Remove DC offset and invert polarity.
- Speed and pitch: make a clip faster or slower without changing its pitch, or change the pitch without
  changing its length, or both.
- Loudness:
  - Live loudness while playing: the last 0.4 seconds and the last 3 seconds, in LUFS.
  - Plain RMS level as a target too (audiobook sites ask for it), for clips and for export.
- Export:
  - Presets in one click: Podcast, Music streaming, Broadcast, 16-bit master, Lossless share,
    Audiobook (ACX) and Archive.
  - Noise-shaped dither for 16-bit files: the faint hiss that rounding leaves is moved up high, where
    ears hear it least.
- The command line gets the same presets and choices (--preset, --rms, --ceiling, --dither).
- Every part TekWave is built from was checked again: all open-source with permissive licences, nothing
  that phones home. See NOTICE and THIRD_PARTY_NOTICES.md.
- Fixed before release:
  - Saving a theme in Settings now keeps it. Before, the window briefly showed the previous theme until
    you saved a second time.
  - The gain-reduction meters drop to 0 as soon as playback stops, instead of slowly fading and staying
    on a stale reading.
  - The build check that compares version numbers now works on Windows files as well as Linux ones.

## 0.1.0 (2026-12-12)

First release: edit and record.

- Multitrack timeline: move clips across time and tracks, trim edges, split at the playhead, delete,
  ripple delete, duplicate, clip gain, fade handles, markers, snap, zoom (to 4K pixel detail), undo and redo.
- Tracks: name, arm, mute, solo, volume, pan, waveform or spectrogram view.
- Recording from any microphone (WASAPI shared mode) onto the armed track, written to disk as it goes so a
  crash never loses a take.
- Playback with loop, live stereo master and input meters with clip lights, integrated loudness (LUFS) readout.
- Built-in effects: 3-band EQ per track and on the master, master gain; per clip: normalize to -16, -14 or
  -23 LUFS or -1 dBFS peak, reverse, silence, fade in and out.
- Import WAV, FLAC, MP3, Ogg Vorbis, AAC/M4A, ALAC and AIFF (more with FFmpeg).
- Export WAV 16/24/32-bit float and FLAC 16/24 built in; MP3, Opus, Ogg and M4A when FFmpeg is installed;
  optional loudness or peak target.
- Open project format: a .tekwave folder (project.json plus audio files) or a single .zip.
- Glass window with the Ember (default) and Jungle themes, custom colours, font and size, 4K/DPI sharp.
- Settings and About (GitHub and overseer.ae links, self-check). Update check is off by default and only
  opens the releases page in your browser.
- No account, no cloud, no telemetry. Windows installer and portable zip.
