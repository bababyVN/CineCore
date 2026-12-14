"""CineCore analysis CLI. Import model libraries only for the requested operation."""
from __future__ import annotations

from pathlib import Path
import argparse

if __package__:
    import sys
    sys.path.insert(0,str(Path(__file__).resolve().parent))

def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument(
        "--mode",
        choices=["atoms", "texts", "images", "transcribe-srt", "enrich-cards", "probe-ram", "enrich-deep", "separate-stem"],
        required=True,
    )
    ap.add_argument("--input", required=True)
    ap.add_argument("--output", required=True)
    ap.add_argument("--thumbs-dir", default="")
    ap.add_argument("--model", default="google/siglip2-so400m-patch14-384")
    ap.add_argument("--no-whisper", action="store_true")
    ap.add_argument("--topic", default="")
    ap.add_argument("--cue", default="")
    ap.add_argument("--words-out", default="")
    ap.add_argument("--vlm-backend", default="auto")
    ap.add_argument("--vlm-model", default="")
    ap.add_argument("--max-atoms", type=int, default=0)
    ap.add_argument("--start-ms", type=int, default=0)
    ap.add_argument("--duration-ms", type=int, default=0)
    args = ap.parse_args()

    if args.mode == "atoms":
        from analyze.pipeline import analyze_atoms
        analyze_atoms(Path(args.input), Path(args.output), Path(args.thumbs_dir), args.model, args.no_whisper, args.topic)
    elif args.mode == "enrich-cards":
        from analyze.pipeline import enrich_cards_mode
        enrich_cards_mode(Path(args.input), Path(args.output), args.model, args.topic)
    elif args.mode == "transcribe-srt":
        w_out = Path(args.words_out) if args.words_out.strip() else None
        from analyze.transcribe import transcribe_audio_to_srt
        transcribe_audio_to_srt(Path(args.input), Path(args.output), w_out)
    elif args.mode == "images":
        from analyze.vision_embed import encode_images
        encode_images(Path(args.input), Path(args.output), args.model)
    elif args.mode == "probe-ram":
        from analyze.pipeline import probe_ram_mode
        probe_ram_mode(args.input, args.output, args.model, args.topic, args.cue)
    elif args.mode == "enrich-deep":
        from analyze.pipeline import enrich_deep_mode
        enrich_deep_mode(Path(args.input), Path(args.output), args.vlm_backend, args.vlm_model, args.max_atoms)
    elif args.mode == "separate-stem":
        from analyze.transcribe import separate_stem_mode
        separate_stem_mode(Path(args.input), Path(args.output), args.start_ms, args.duration_ms)
    else:
        from analyze.vision_embed import encode_texts
        encode_texts(Path(args.input), Path(args.output), args.model)


if __name__ == "__main__":
    main()
