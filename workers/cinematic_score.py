"""Arrange original, picture-timed phrases from local single notes or a quiet mallet synth."""
from __future__ import annotations
import argparse, json, re, tempfile
from pathlib import Path

import numpy as np
import soundfile as sf

RATE = 48000
# One entry per bar. Root MIDI note and major/minor third. No melody is imported.
MOODS = {
    "curious": [(45,3),(50,3),(41,4),(43,4)],
    "tense": [(38,3),(39,4),(46,4),(45,4)],
    "urgent": [(40,3),(43,4),(38,4),(45,3)],
    "warm": [(41,4),(48,4),(45,3),(43,4)],
    "reflective": [(50,3),(46,4),(41,4),(48,4)],
    "neutral": [(48,4),(45,3),(41,4),(43,4)],
    "sad": [(45,3),(40,3),(41,4),(38,3)],
    "funny": [(48,4),(50,3),(43,4),(48,4)],
    "upbeat": [(43,4),(50,4),(40,3),(48,4)],
}
# VSCO CE has both scientific and shifted octave labels.
BANK = {"pizzT": ("pizz", 12), "spic": ("short", 12), "susvib": ("cello", 12),
        "VlnEns_susVib": ("strings", 12), "MOHorn_sus": ("horn", 12),
        "UR1": ("piano", 0), "KSHarp": ("harp", 0), "BKCtbss_Pizz": ("bass", 12)}


def _bank(root):
    bank = {}
    if root:
        for p in sorted(root.iterdir()):
            if p.suffix.lower() not in {".wav", ".flac"} or p.is_symlink() or not p.is_file():
                continue
            match = re.fullmatch(r"(.+?)_([A-G])([0-7])(?:_.*)?", p.stem)
            if match and (family := next((k for k in BANK if k.lower()==match[1].lower()), None)):
                kind, offset = BANK[family]
                midi = 12*(1+int(match[3])) + "C D EF G A B".index(match[2]) + offset
                bank.setdefault(kind, {}).setdefault(midi, p)
    return bank


def _read(path):
    with sf.SoundFile(path) as f:
        if not 8000 <= f.samplerate <= 192000 or not 1 <= f.channels <= 8:
            raise ValueError("Invalid instrument sample")
        x = f.read(8*f.samplerate, dtype="float32", always_2d=True).mean(axis=1)
        sr = f.samplerate
    if not len(x) or not np.isfinite(x).all() or max(abs(x.min()), x.max()) < 1e-6:
        raise ValueError(f"Silent or invalid instrument {path.name}")
    x /= np.max(np.abs(x))
    onset = np.flatnonzero(abs(x) > .022)[0]
    return x[max(0, onset-round(.008*sr)):], sr


def _mallet(midi):
    t = np.arange(RATE*3, dtype="d")/RATE
    a = 2*np.pi*440 * 2**((midi-69)/12) * t
    return ((np.sin(a) + .39*np.sin(a*2.006)*np.exp(-4*t) +
             .23*np.sin(a*3.97)*np.exp(-7*t))*np.exp(-2.3*t)).astype("f"), RATE


def _beat(value, name, low, high):
    if type(value) not in (int, float) or not low <= value <= high:
        raise ValueError(f"Invalid {name}")
    return value


def arrange(duration, mood, sample_dir, seed=11, sections=None):
    _beat(duration, "duration", .01, 300)
    mood = mood.lower()
    if sections is None:
        sections = [{"start_s": 0, "end_s": duration, "mood": mood, "style": "arc"}]
    if not isinstance(sections, list) or not 1 <= len(sections) <= 1000:
        raise ValueError("Supply non-empty score sections")
    bank, cache = _bank(sample_dir), {}
    rng = np.random.default_rng(seed)
    mix = np.zeros((round(duration*RATE), 2), dtype="f")
    previous, phrases = 0, []
    for section in sections:
        first = _beat(section.get("start_s"), "section in", previous, duration)
        last = _beat(section.get("end_s"), "section out", first+.001, duration)
        previous = last
        name = section.get("mood", mood)
        style = section.get("style", "arc")
        if name not in MOODS or style not in ("arc", "pulse", "pizzicato", "lift", "still"):
            raise ValueError("Unknown mood or style")
        beat = 60/_beat(section.get("bpm", 108), "tempo", 40, 200)
        strength = _beat(section.get("intensity", .78), "intensity", .01, 1)
        stop = round(last*RATE)
        section_mix = mix[round(first*RATE):stop]

        def play(kind, midi, when, volume, length, pan, attack=.008, tail=.18):
            if when >= last:
                return
            choices = bank.get(kind)
            if choices:
                base = min(choices, key=lambda k: abs(k-midi))
                key = choices[base]
                if key not in cache:
                    cache[key] = _read(key)
                sample, sr = cache[key]
            else:
                # ponytail: plucked fallback only. Supply the sample bank for sustained colours.
                base = midi
                sample, sr = _mallet(midi)
                volume *= .57
            speed = (sr/RATE) * 2**((midi-base)/12)
            start = round(RATE*when)
            n = min(round(RATE*length), stop-start, int(len(sample)/speed))
            if n < 4:
                return
            wave = np.interp(np.arange(n)*speed, np.arange(len(sample)), sample).astype("f")
            i, j = max(1,min(n//2,round(attack*RATE))), max(1,min(n//2,round(tail*RATE)))
            wave[:i] *= np.linspace(0,1,i)
            wave[-j:] *= np.linspace(1,0,j)
            wave *= volume*strength*rng.uniform(.94,1.04)
            mix[start:start+n] += wave[:,None]*np.sqrt([(1-pan)/2,(1+pan)/2])

        for bar, at in enumerate(np.arange(first, last, 4*beat)):
            root, third = MOODS[name][bar%4]
            chord = (root, root+7, root+12, root+12+third, root+19)
            phase = (at-first)/(last-first)
            part = style if style != "arc" else ("pizzicato" if phase<.24 else "pulse" if phase<.55 else "lift" if phase<.82 else "still")
            phrases.append({"at_s": round(float(at), 4), "style": part, "mood": name, "bar": bar})
            play("piano", root-12 if part=="still" else root, at, .41, beat*5, -.12)
            if part != "still":
                play("bass", root-12, at, .56, 2.6*beat, -.06)
            if part in ("pulse", "pizzicato"):
                for j, pitch in enumerate((0,1,2,1,0,1,3,2) if bar%2==0 else (0,1,2,4,1,2,1,3)):
                    if part == "pizzicato" and j in (1,3,4,7):
                        continue
                    t = at+j*.5*beat + (0 if j==0 else rng.uniform(-.009,.009))
                    play("pizz" if part=="pizzicato" else "short", chord[pitch], t,
                         [.42,.19,.31,.24,.37,.22,.32,.18][j], .86*beat, -.42 if j%2 else .29)
            if part == "pizzicato":
                play("harp", chord[3]+12, at+1.5*beat, .23, 2*beat, .45)
            else:
                play("cello", chord[1], at, .18, 4.4*beat, -.54, .27, .6)
                play("strings", chord[3], at+.2*beat, .16, 4.1*beat, .52, .43, .65)
                play("harp", chord[4], at+(1.5 if bar%2 else .5)*beat, .24, 3.2*beat, .28)
            if part == "lift":
                play("horn", chord[2], at, .24, 4*beat, -.25, .38, .42)
                play("strings", chord[4], at+.48*beat, .15, 3.93*beat, -.42, .59, .75)
                for j, pitch in enumerate((0,1,2,4,3,2)):
                    play("harp", chord[pitch]+12, at+(1+j/3)*beat, .17+.018*j, beat*2.7, .55-j*.18)
        # Short, unequal early reflections stay inside each cue's authored stop.
        dry = section_mix.copy()
        for ms, gain in ((27,.13),(53,.083),(83,.055),(131,.044),(197,.032)):
            delay = round(ms*RATE/1000)
            section_mix[delay:] += gain * dry[:-delay,::-1]
        fade = min(len(section_mix)//2, round(RATE*_beat(section.get("release_s",.16), "release", .002, 8)))
        section_mix[-fade:] *= np.linspace(1,0,fade)[:,None]
    peak = float(np.max(abs(mix)))
    if peak < 1e-6:
        raise ValueError("Empty score")
    mix *= .68/peak
    return mix, {"schema":1, "duration_s":duration, "sample_rate":RATE, "mood":mood, "seed":seed,
                 "phrases":phrases, "sections":sections, "library":str(sample_dir) if sample_dir else None,
                 "sample_count":sum(map(len, bank.values())), "used_samples":sorted(p.name for p in cache),
                 "engine":"sample_and_synth" if bank else "mallet_fallback"}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--duration", type=float, required=True)
    ap.add_argument("--mood", default="neutral")
    ap.add_argument("--sample-dir", type=Path)
    ap.add_argument("--plan", type=Path)
    ap.add_argument("--manifest", type=Path)
    args = ap.parse_args()
    manifest = args.manifest or args.out.with_suffix(".json")
    if args.out.suffix.lower() != ".wav" or manifest.suffix.lower() != ".json" or (
            args.plan and args.plan.resolve() in (manifest.resolve(),args.out.resolve())):
        ap.error("Choose a WAV and a separate JSON manifest")
    if args.sample_dir and args.out.resolve().parent == args.sample_dir.resolve():
        ap.error("Write outside the sample bank")
    plan = json.loads(args.plan.read_text("utf-8-sig")) if args.plan else {}
    _beat(args.duration,"duration",.01,86400)
    if args.duration>300 and plan.get("sections"):
        ap.error("Render authored cues in chapters up to 300 seconds")
    args.out.parent.mkdir(parents=True, exist_ok=True)
    manifest.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=args.out.parent) as folder:
        dest = Path(folder)/"score.wav"
        frames = round(args.duration*RATE)
        with sf.SoundFile(dest,"w",RATE,2,"PCM_24") as out:
            phases, names = [], set()
            while out.tell() < frames:
                offset = out.tell()/RATE
                n = min(frames-out.tell(),300*RATE)
                if 0 < frames-out.tell()-n < RATE:
                    n -= RATE
                audio, meta = arrange(n/RATE,args.mood,args.sample_dir,plan.get("seed",11)+len(phases),plan.get("sections"))
                phases.extend(dict(p,at_s=round(p["at_s"]+offset,4)) for p in meta["phrases"])
                names.update(meta["used_samples"])
                out.write(audio)
        meta.update(duration_s=args.duration,phrases=phases,used_samples=sorted(names))
        dest.replace(args.out)
    manifest.write_text(json.dumps(meta,indent=2,allow_nan=False), encoding="utf8")
    print(json.dumps({"out":str(args.out),"manifest":str(manifest),"sample_count":meta["sample_count"],
                      "duration_s":args.duration,"bars":len(phases),"engine":meta["engine"]}))

if __name__ == "__main__":
    main()
