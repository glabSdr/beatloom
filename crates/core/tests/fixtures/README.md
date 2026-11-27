# Test fixtures

0.5 s, 440 Hz sine tones used by `tests/render.rs` (`decodes_mp3_ogg_flac_fixtures`,
`sampler_channels_play_mp3_ogg_flac`). They were generated once with ffmpeg 6.1.1. ffmpeg is a
development-time tool only; it is not a build or runtime dependency.

```sh
ffmpeg -f lavfi -i "sine=frequency=440:sample_rate=44100:duration=0.5" -ac 1 -c:a libmp3lame -b:a 64k tone440_mono_44k.mp3
ffmpeg -f lavfi -i "sine=frequency=440:sample_rate=22050:duration=0.5" -ac 1 -c:a libvorbis -q:a 2 tone440_mono_22k.ogg
ffmpeg -f lavfi -i "sine=frequency=440:sample_rate=48000:duration=0.5" -ac 2 -c:a flac -sample_fmt s16 tone440_stereo_48k.flac
```
