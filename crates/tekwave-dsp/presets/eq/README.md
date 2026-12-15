# TekWave factory EQ presets

MIT licence, same as TekWave. Each file is one preset (`.tekeq.json`, format `tekwave-eq-preset` version 1).

All seven are built from published standards only: the time constants come from the standard or a reliable public summary, and each file names its source. No other app's presets, Nyquist code or curve data were used. Each curve is checked in `crates/tekwave-dsp/tests/eq.rs` against the analog formula |H(f)| = prod|1 + j2πf·tz| / prod|1 + j2πf·tp|, normalised at `ref_hz`.

| File | Curve | Source |
|---|---|---|
| riaa-playback | RIAA 3180/318/75 µs | Wikipedia "RIAA equalization"; values at natural-sound.eu/riaa |
| fm-deemphasis-50us | 50 µs | electronics-notes.com (Europe 50 µs, North America 75 µs) |
| fm-deemphasis-75us | 75 µs | same |
| cd-deemphasis-50-15us | 50/15 µs | IEC 60908 control field text ("with pre-emphasis 50/15 μs") |
| tape-nab-3180-50us | 3180/50 µs | NAB Standard 1965, Annex B |
| tape-cassette-type1-3180-120us | 3180/120 µs | Richard L. Hess, citing IASA TC-04 |
| tape-cassette-type2-3180-70us | 3180/70 µs | same |

**Tape presets assume a raw tape-head signal.** The three tape curves are the playback-amplifier response for an ideal head: they turn a raw head signal recorded through a flat (un-equalised) preamp into flat audio. Audio from a normal tape deck's line output is already equalised; do not apply them to it.

Open-reel IEC 70 µs and 35 µs are not included: that standard has no low-frequency time constant, which would need unlimited bass gain.
