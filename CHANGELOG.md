# Changelog

TekWave uses semantic versioning (major.minor.patch).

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
