# Local recordings

The manifest identifies 19 audio files from [the credited collection](https://github.com/OpenMontageInc/OpenMontage/blob/main/.agents/skills/hyperframes-media/assets/sfx/CREDITS.md).
Review [the Pixabay terms](https://pixabay.com/service/license-summary/) before use. Standalone recordings are not included in the source archive.
Run `python workers/sfx_install.py` from the repository root to populate the local cache, or set
`CINECORE_SFX_MANIFEST` to your own JSON list. Paths in that file are relative to its directory.
The exporter measures the actual duration of each recording with ffprobe. A missing recording falls back to the existing project pack or synthesized audio.
