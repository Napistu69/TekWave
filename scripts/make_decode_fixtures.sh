#!/usr/bin/env bash
# Regenerates the small decoder test files in crates/tekwave-io/tests/fixtures/.
# Run by hand on a developer machine only. FFmpeg is used here as a test-data generator;
# it is never linked into or shipped with TekWave. The tones are our own (MIT, like the app).
set -euo pipefail
cd "$(dirname "$0")/../crates/tekwave-io/tests/fixtures"
SRC="aevalsrc=0.5*sin(2*PI*440*t)|0.25*sin(2*PI*660*t):s=44100:d=0.25"
ff() { ffmpeg -nostdin -hide_banner -loglevel error -y -f lavfi -i "$SRC" -map_metadata -1 -fflags +bitexact "$@"; }
ff -c:a pcm_f32le ref-f32.wav
ff -c:a pcm_u8 pcm-u8.wav
ff -c:a pcm_s16le pcm-s16.wav
ff -c:a pcm_s24le pcm-s24.wav
ff -c:a pcm_s32le pcm-s32.wav
ff -c:a pcm_f64le pcm-f64.wav
ff -c:a pcm_s16le -rf64 always pcm-s16-rf64.wav
ff -c:a pcm_alaw alaw.wav
ff -c:a pcm_mulaw mulaw.wav
ff -c:a adpcm_ima_wav ima-adpcm.wav
ff -c:a adpcm_ms ms-adpcm.wav
ff -c:a pcm_s16be s16.aiff
ff -c:a pcm_s24be s24.aiff
ff -c:a pcm_f32be -f aiff f32.aifc
ff -c:a flac -sample_fmt s16 s16.flac
ff -c:a flac -sample_fmt s32 -bits_per_raw_sample 24 s24.flac
ff -c:a alac -sample_fmt s16p alac16.m4a
ff -c:a alac -sample_fmt s32p alac24.m4a
ff -c:a libmp3lame -b:a 192k tone.mp3
ff -c:a libvorbis -q:a 6 tone.ogg
ff -c:a aac -b:a 192k aac.m4a
ff -c:a aac -b:a 192k -f adts tone.aac
ff -c:a libopus opus.ogg
