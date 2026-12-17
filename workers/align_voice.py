"""Bind authored beats to recorded words without replacing the script.

Input words use absolute milliseconds. StoryNode.words use beat-local time.
Only move a cut between consecutive, locally verified speech anchors. Keep
fixed graphics, quotes and explicit pauses on their authored clocks.
"""
import argparse
import copy
import difflib
import json
import subprocess
from pathlib import Path
import unicodedata


def read(path):
    return json.loads(path.read_text(encoding="utf-8-sig"))


def write(path, obj):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(obj, ensure_ascii=False, indent=2), encoding="utf-8")


def norm(s):
    return "".join(c for c in unicodedata.normalize("NFC", s).casefold() if c.isalnum())


def transcribe(audio, language):
    import numpy as np
    from faster_whisper import WhisperModel

    # Decode through the same FFmpeg as the renderer. Do not depend on the
    # installed PyAV signature or fetch models without the operator's request.
    model = WhisperModel("small", device="cpu", compute_type="int8",
                         local_files_only=True, cpu_threads=5)
    raw = subprocess.check_output(["ffmpeg", "-nostdin", "-v", "error", "-i", str(audio),
                                   "-vn", "-ac", "1", "-ar", "16000", "-f", "f32le", "-"])
    samples = np.frombuffer(raw, dtype="<f4").copy()
    segments, _ = model.transcribe(
        samples, language=None if language in ("", "auto", None) else language,
        condition_on_previous_text=False, beam_size=3, word_timestamps=True
    )
    return [{"word": w.word.strip(), "start_ms": round(w.start*1000),
             "end_ms": round(w.end*1000), "confidence": round(w.probability, 4)}
            for s in segments for w in (s.words or []) if w.word.strip()]


def protected(n):
    return (n.get("tier") == "quote" or n.get("is_breather") or n.get("channel") == "gfx"
            or n.get("direction") or n.get("pinned_atom_id")
            or n.get("overlay_elements") or n.get("gfx_html_path") or n.get("j_cut_ms")
            or n.get("pre_pause_ms") or n.get("post_pause_ms") or n.get("words"))


def reconcile_subtitles(ns, words):
    """Unroll a repeated SRT line only where speech supports one occurrence.

    Match the normalized suffix/prefix, but keep the authored spelling and
    punctuation on each side. An unresolved repeat remains in the script.
    """
    edits, pending = [], []
    for left, right in zip(ns, ns[1:]):
        cut = right["start_ms"]
        if left["end_ms"] != cut:
            continue
        a, b = (n["narration"].split() for n in (left, right))
        x, y = (list(map(norm, v)) for v in (a, b))
        count = next((j for j in range(min(len(x), len(y)), 2, -1) if x[-j:] == y[:j]), 0)
        if not count:
            continue
        phrase = y[:count]
        def uncertain():
            pending.append(dict(beat=right["id"], reason="repeated_subtitle",
                                overlap_words=count))
        if (any(protected(n) or n.get("is_hook") for n in (left, right))
                or len(set(phrase)) < 3 or not all(phrase)):
            uncertain()
            continue
        local = [w for w in words if left["start_ms"]-200 <= w["start_ms"] < right["end_ms"]+200]
        heard = [norm(w["word"]) for w in local]
        # Search for a second reading, even a low-confidence one. A repeated
        # phrase in the actual dialogue must stay in both lines.
        def anchors(tokens):
            seq = difflib.SequenceMatcher(None, phrase, tokens, autojunk=False)
            return [(i+k, j+k) for i, j, size in seq.get_matching_blocks() for k in range(size)]
        hits = anchors(heard)
        seen = {j for _, j in hits}
        rest = anchors([w for j, w in enumerate(heard) if j not in seen])
        good = [(i, (local[j]["start_ms"]+local[j]["end_ms"])//2)
                for i, j in hits if local[j].get("confidence", 1.0) >= 0.35]
        if (len(good) < max(3, (count+1)//2) or len(rest) >= max(3, (count+2)//3)
                or len({phrase[i] for i, _ in good}) < 3
                or good[0][1] > cut+350 or good[-1][1] < cut-350
                or any(v-u > 1400 for (_, u), (_, v) in zip(good, good[1:]))):
            uncertain()
            continue
        # Assign each confirmed word by its audio midpoint. For recognition
        # gaps choose the nearest boundary between adjacent anchors.
        prev = [(i, t) for i, t in good if t < cut]
        following = [(i, t) for i, t in good if t >= cut]
        if prev and following:
            i, u = prev[-1]
            j, v = following[0]
            split = min(j, max(i+1, int(i + (cut-u)*(j-i)/(v-u) + 0.5)))
        else:
            split = count if prev else 0
        keep_left, keep_right = a[:len(a)-count+split], b[split:]
        if not keep_left or not keep_right:
            uncertain()
            continue
        for node, tokens in ((left, keep_left), (right, keep_right)):
            txt = " ".join(tokens)
            if node.get("visual_cue") == node["narration"]:
                node["visual_cue"] = txt
            node["narration"] = txt
        edits.append(dict(beat=right["id"], overlap_words=count, left_words=split,
                          matched_anchors=len(good)))
    return edits, pending


def align(blueprint, events):
    bp = copy.deepcopy(blueprint)
    ns = bp["nodes"]
    if not ns or not events:
        raise ValueError("Empty script or word timings")
    raw = [e for e in events if norm(e["word"]) and e["end_ms"] > e["start_ms"]]
    if not raw or any(e["start_ms"] < 0 or (i and e["start_ms"] < raw[i-1]["start_ms"])
                      for i, e in enumerate(raw)):
        raise ValueError("Word timings must be absolute and ordered")
    edits, pending = reconcile_subtitles(ns, raw)
    tokens, owners = [], []
    for i, n in enumerate(ns):
        if n.get("tier") == "quote" or n.get("is_breather"):
            continue
        for w in n["narration"].split():
            if norm(w):
                tokens.append(norm(w))
                owners.append((i, w))
    matches = [[] for _ in ns]
    matcher = difflib.SequenceMatcher(None, tokens, [norm(w["word"]) for w in raw], autojunk=False)
    for a, b, size in matcher.get_matching_blocks():
        for k in range(size):
            i, word = owners[a+k]
            e = raw[b+k]
            if (e.get("confidence", 1) >= 0.25
                    and ns[i]["start_ms"] - 1600 <= e["start_ms"] <= ns[i]["end_ms"] + 1600):
                matches[i].append((a+k, b+k, word))
    ratio = sum(map(len, matches)) / max(1, len(tokens))
    report = dict(matched_fraction=round(ratio, 4), adjusted=[], review=pending, subtitle_edits=edits, timed_beats=0)
    if ratio < 0.45:
        raise ValueError(f"Only {ratio:.0%} of script words matched locally. Check language and recording.")
    for i in range(1, len(ns)):
        left, right = ns[i-1:i+1]
        if protected(left) or protected(right) or left["end_ms"] != right["start_ms"]:
            continue
        if not matches[i-1] or not matches[i]:
            continue
        a, u, _ = matches[i-1][-1]
        b, v, _ = matches[i][0]
        # No guessing in a missing phrase, repeated subtitle or ASR dropout.
        if b != a+1 or v != u+1 or len(matches[i-1]) + len(matches[i]) < 4:
            continue
        lo, hi = raw[u]["end_ms"], raw[v]["start_ms"]
        old = right["start_ms"]
        if hi < lo or hi-lo > 1400 or lo <= old <= hi:
            continue
        cut = (lo + hi) // 2
        if (45 <= abs(cut-old) <= 800 and cut-left["start_ms"] >= 550
                and right["end_ms"]-cut >= 550):
            left["end_ms"] = right["start_ms"] = cut
            report["adjusted"].append(dict(beat=right["id"], was_ms=old, cut_ms=cut))
    for n, hits in zip(ns, matches):
        if n.get("tier") == "quote" or n.get("is_breather") or n.get("words"):
            continue
        words = [w for w in n["narration"].split() if norm(w)]
        if not words:
            continue
        fraction = len(hits) / len(words)
        if fraction < 0.55:
            report["review"].append(dict(beat=n["id"], reason="weak_transcript_match",
                                         matched_fraction=round(fraction, 3)))
        # Partial transcripts must not delete numbers, names or negations
        # from the caption. Only supply complete, ordered word timings.
        if len(words) != len(hits):
            continue
        times = []
        for _, j, w in hits:
            a = max(n["start_ms"], raw[j]["start_ms"])
            b = min(n["end_ms"], raw[j]["end_ms"])
            if b <= a:
                break
            times.append(dict(word=w, start_ms=a-n["start_ms"], end_ms=b-n["start_ms"]))
        if len(times) == len(words):
            n["words"] = times
            report["timed_beats"] += 1
    return bp, report


if __name__ == "__main__":
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--blueprint", type=Path, required=True)
    ap.add_argument("--words", type=Path)
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--report", type=Path, required=True)
    args = ap.parse_args()
    bp = read(args.blueprint)
    if args.words:
        events = read(args.words)
    else:
        events = transcribe(Path(bp["voice_path"]), bp.get("language"))
        write(args.out.with_suffix(".words.json"), events)
    bp, rep = align(bp, events)
    write(args.report, rep)
    write(args.out, bp)
    print(f'Voice alignment: {rep["matched_fraction"]:.1%} matched, {len(rep["adjusted"])} cuts moved, '
          f'{len(rep["subtitle_edits"])} subtitle overlaps resolved, '
          f'{len(rep["review"])} issues to review')
