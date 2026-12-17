"""Check a rendered MP4 against a draft, source windows and an independent VO reference.

Example: python workers/sync_qc.py --draft D --program P.mp4 --solved S.json
    --vault V.json --reference original.wav --out report.json
Use --reference only when A1 is a continuous recording on the picture clock.
For a compact VO pass --compare-slices instead. This checks the encoded signal
against the A1 edit decisions, not the correctness of those decisions.
"""
import argparse
from fractions import Fraction
import json
from pathlib import Path
import subprocess
import numpy as np

SR = 12000
LOCAL = ["-protocol_whitelist", "file,pipe"]


def read(p):
    return json.loads(p.read_text(encoding="utf-8-sig"))


def streams(p):
    data = subprocess.check_output(["ffprobe", "-v", "error", *LOCAL, "-of", "json",
        "-show_entries", "stream=codec_type,duration,avg_frame_rate,nb_frames,start_time", str(p)])
    return {st["codec_type"]: st for st in json.loads(data)["streams"]}


def pcm(p, seconds):
    b = subprocess.check_output(["ffmpeg", "-v", "error", "-nostdin", *LOCAL, "-i", str(p),
        "-t", f"{seconds:.6f}", "-map", "0:a:0", "-vn", "-af", "highpass=f=140",
        "-ar", str(SR), "-ac", "1", "-f", "f32le", "-"])
    return np.frombuffer(b, dtype="<f4")


def match(template, haystack, expected):
    """Normalized cross-correlation, returning signed delay of the rendered audio."""
    n = len(template)
    if n < round(0.24 * SR) or len(haystack) < n:
        return None
    template = template.astype("float64")
    template -= template.mean()
    power = template @ template
    if power < n * 1e-8:
        return None
    signal = haystack.astype("float64")
    count = len(signal) - n + 1
    size = 1 << (len(signal) + n - 2).bit_length()
    xy = np.fft.irfft(np.fft.rfft(signal, size) * np.fft.rfft(template, size).conj(), size)[:count]
    sums = np.concatenate(([0.0], np.cumsum(signal)))
    energy = np.concatenate(([0.0], np.cumsum(signal**2)))
    e = energy[n:] - energy[:-n] - (sums[n:] - sums[:-n])**2/n
    coef = xy / np.sqrt(power * np.maximum(e, 1e-10))
    i = int(coef.argmax())
    return {"lag_ms": round(1000*(i-expected)/SR, 3), "correlation": round(float(coef[i]), 5)}


def compare(ref, rendered, groups, tolerance):
    hits, uncertain, late = [], [], []
    for src_ms, at_ms, length_ms, beat in groups:
        n = round(min(1650, length_ms)*SR/1000)
        offset = max(0, (length_ms - 1650)/2)
        src = round((src_ms+offset)*SR/1000)
        base = round((at_ms+offset)*SR/1000)
        lo, hi = max(0, base-SR), min(len(rendered), base+n+SR)
        result = match(ref[src:src+n], rendered[lo:hi], base-lo)
        row = dict(beat_id=beat, at_ms=round(at_ms+offset), **(result or {}))
        if result is None or row["correlation"] < 0.45:
            uncertain.append(row)
        else:
            hits.append(row)
            if abs(row["lag_ms"]) > tolerance:
                late.append(beat)
    return dict(windows=hits, inconclusive=uncertain, out_of_sync=late,
        tolerance_ms=tolerance, max_abs_lag_ms=max((abs(h["lag_ms"]) for h in hits), default=None),
        min_correlation=min((h["correlation"] for h in hits), default=None))


def _thumbnail(path, at_us, width, height, still=False, overlay=False):
    """Decode one frame at its absolute media time. Fail closed on missing video."""
    seek = [] if still else ["-ss", f"{max(0,at_us)/1e6:.6f}"]
    vf = (f"scale={width}:{height}:force_original_aspect_ratio=decrease:"
          f"force_divisible_by=2:flags=area,pad={width}:{height}:(ow-iw)/2:(oh-ih)/2:0x08141b")
    if overlay:
        vf=f"scale={width}:{height}:flags=area"
    if path.suffix.lower()==".webm":
        seek+=[ "-c:v", "libvpx-vp9" ]
    b = subprocess.check_output(["ffmpeg","-nostdin","-v","error",*LOCAL,"-threads","2",
        *seek,"-i",str(path),"-map","0:v:0","-frames:v","1","-an","-vf",vf,
        "-pix_fmt","rgba" if overlay else "rgb24","-f","rawvideo","-"],timeout=45)
    channels=4 if overlay else 3
    if len(b)!=height*width*channels:
        raise ValueError(f"No video at {at_us/1e6:.3f}s in {path.name}")
    return np.frombuffer(b,dtype=np.uint8).reshape(height,width,channels).astype(float)


def _framing(frame, segment, elapsed):
    clip=segment.get("clip") or {}
    center=clip.get("transform") or {}
    def prop(name,default):
        keys=next((s["keyframe_list"] for s in segment.get("common_keyframes",[])
                   if s["property_type"]==name),[])
        points=sorted((k["time_offset"],k["values"][0]) for k in keys if k["values"])
        return float(np.interp(elapsed,*zip(*points))) if points else default
    z=max(1,min(4,prop("KFTypeScaleX",clip.get("scale",{}).get("x",1))))
    x=prop("KFTypePositionX",center.get("x",0))
    y=prop("KFTypePositionY",center.get("y",0))
    h,w=frame.shape[:2]
    def grid(n,delta):
        start=np.clip(n/2-(1+delta)*n/(2*z),0,n-n/z)
        return np.clip(np.rint(start+(np.arange(n)+0.5)/z-0.5).astype(int),0,n-1)
    return frame[grid(h,-y)[:,None],grid(w,x)]


def check_pictures(program, data, v1, tl, media, fps):
    """Compare a center frame per cut. Graphics and reframing can obscure a match."""
    from concurrent.futures import ThreadPoolExecutor
    config=data.get("canvas_config",{})
    ar=config.get("width",1920)/max(1,config.get("height",1080))
    h,w=(72, max(8,2*round(36*ar))) if ar<=1 else (max(8,2*round(64/ar)),128)
    overlays=[s for k in ("V2","V3","V4","V5","V6") for t in data["tracks"]
              if t["name"].split("_",1)[0]==k for s in t["segments"] if s.get("visible",True)]
    def measure(pair):
        seg, sn=pair
        beat=sn["node"]["id"]
        t,r=seg["target_timerange"],seg["source_timerange"]
        mat=media[seg["material_id"]]
        # Select the real presentation timestamp, not the following frame
        # returned by seeking to a time between two frames.
        start=t["start"]
        frame=round((start+t["duration"]/2)*fps/1e6)
        clock=round(1e6*frame/fps)
        elapsed=min(t["duration"]-1,max(0,clock-start))
        source=r["start"]+round(elapsed*r["duration"]/t["duration"])
        row=dict(beat_id=beat,frame=frame,at_ms=round(clock/1000,2),source_ms=round(source/1000,2))
        try:
            ref=_thumbnail(Path(mat["path"]),source,w,h,mat.get("type")=="photo")
            out=_thumbnail(program,clock-500,w,h)
            ref=_framing(ref,seg,elapsed)
            # A map or a title card may fully replace V1. Reconstruct the
            # expected pixels using the actual upper layer and its own alpha.
            for overlay in overlays:
                g=overlay["target_timerange"]
                offset=clock-g["start"]
                if not 0<=offset<g["duration"]:
                    continue
                m=media[overlay["material_id"]]
                off=overlay["source_timerange"]["start"]+offset
                rgba=_thumbnail(Path(m["path"]),off,w,h,m.get("type")=="photo",True)
                alpha=np.clip(overlay.get("clip",{}).get("alpha",1.)*rgba[:,:,3:4]/255,0,1)
                ref=rgba[:,:,:3]*alpha+ref*(1-alpha)
                row.setdefault("overlays",[]).append(dict(media=Path(m["path"]).name,coverage=round(float(alpha.mean()),3)))
        except (ValueError,subprocess.SubprocessError,OSError) as e:
            return dict(row,review="unreadable_frame",detail=str(e))
        # Avoid lower thirds, subtitles, watermarks and most of the bar area.
        def pool(img):
            crop=img[h//6:h*3//4,w//8:w*7//8]
            a,b=crop.shape[0]//2,crop.shape[1]//2
            return crop[:a*2,:b*2].reshape(a,2,b,2,3).mean(axis=(1,3))
        a,b=pool(ref),pool(out)
        diff=float(np.mean(np.abs(a-b)))
        x,y=[v.mean(axis=2).flatten() for v in (a,b)]
        corr=float(np.corrcoef(x,y)[0,1]) if min(x.std(),y.std())>2 else None
        row.update(rgb_mae=round(diff,2),luma_correlation=round(corr,4) if corr is not None else None)
        if diff>38 or (diff>17 and (corr is None or corr<0.55)):
            row["review"]="compare_frame_or_overlay"
        return row
    with ThreadPoolExecutor(max_workers=3) as pool:
        return list(pool.map(measure,zip(v1,tl["nodes"])))


def clock_report(draft, program, solved, vault, reference=None, compare_slices=False, tolerance=40,
                 pictures=False):
    data = read(draft/"draft_content.json")
    tl = read(solved)
    atoms = {a["atom_id"]: a for a in read(vault)["atoms"]}
    tracks = {t["name"].split("_",1)[0]:sorted(t["segments"],key=lambda s:s["target_timerange"]["start"])
              for t in data["tracks"]}
    media = {m["id"]:m for k in ("videos","audios") for m in data["materials"][k]}
    issues = []
    review = []
    def warn(code, beat=-1, detail=None):
        issues.append(dict(issue=code, beat_id=beat, detail=detail))
    total = data["duration"]
    info = streams(program)
    fps = Fraction(info["video"]["avg_frame_rate"])
    frames = int(info["video"]["nb_frames"])
    expected = int(Fraction(total,10**6)*fps+Fraction(1,2))
    if frames != expected:
        warn("frame_count",detail=[expected,frames])
    for ch in ("audio","video"):
        delta = abs(float(info[ch]["duration"])-total/1e6)
        if delta > (0.5/float(fps)+0.001 if ch=="video" else 0.025):
            warn("duration_mismatch",detail=[ch,delta])
        if abs(float(info[ch].get("start_time",0))) > 0.003:
            warn("stream_start",detail=ch)
    checked = 0
    playback_rows, spans = [], []
    v1, a1 = tracks["V1"], tracks.get("A1",[])
    if len(v1) != len(tl["nodes"]):
        warn("v1_count")
    pos = 0
    for seg, sn in zip(v1, tl["nodes"]):
        n = sn["node"]
        beat = n["id"]
        a = atoms.get(sn["chosen_atom_id"])
        t,s = seg["target_timerange"],seg["source_timerange"]
        path=media[seg["material_id"]]["path"]
        start,end=t["start"],t["start"]+t["duration"]
        if pos != start or [start,end] != [1000*n["start_ms"],1000*n["end_ms"]]:
            warn("v1_clock",beat)
        pos=end
        spans.append((start/1000, start/1000, t["duration"]/1000, beat))
        if not a:
            warn("no_take",beat)
            continue
        if a["kind"] != "photo":
            if Path(path).resolve() != Path(a["uri"]).resolve():
                review.append({"beat_id":beat,"issue":"baked_visual_check_manually"})
            else:
                checked+=1
                low, high = a["start_ms"]*1000, a["end_ms"]*1000
                if s["start"] < low or (high > low and s["start"]+s["duration"] > high):
                    warn("source_outside_selected_shot",beat)
                speed = s["duration"]/t["duration"]
                if abs(speed-seg.get("speed",1))>1e-4:
                    warn("speed_mismatch",beat)
                if n.get("tier")=="quote" and abs(speed-1)>1e-4:
                    warn("retimed_dialogue",beat)
                playback_rows.append(dict(beat_id=beat,source_start_ms=s["start"]/1000,
                    source_end_ms=(s["start"]+s["duration"])/1000,rate=round(speed,5)))
        if n.get("tier")!="quote" and seg.get("volume",1)>0 and media[seg["material_id"]].get("has_audio"):
            warn("unplanned_film_audio",beat)
    if pos!=total:
        warn("v1_end")
    ranges = []
    for seg in a1:
        t,s = seg["target_timerange"],seg["source_timerange"]
        st,at,length=s["start"]/1000,t["start"]/1000,t["duration"]/1000
        ranges.append([st,at,length])
        if t["duration"] != s["duration"]:
            warn("retimed_voice")
        if reference and abs(st-at)>1:
            warn("a1_clock",detail=[st,at])
    if reference and (len(ranges)!=1 or any(ranges[0][:2]) or abs(ranges[0][2]*1000-total)>50000):
        warn("a1_not_continuous",detail=ranges)
    if tl.get("premixed") and any(tracks.get(k) for k in ("A2","A3","A4","A5")):
        warn("audio_added_to_mix")
    measurement=None
    if reference or compare_slices:
        ref_path=reference or Path(tl["voice_path"])
        if compare_slices and not reference:
            spans=[]
            for st,at,length in ranges:
                for i in range(0,round(length),3000):
                    spans.append((st+i,at+i,min(length-i,3000),round(at+i)))
        measured=pcm(program,total/1e6)
        independent=pcm(ref_path,total/1e6)
        measurement=compare(independent,measured,spans,tolerance)
        if measurement["out_of_sync"]:
            warn("audio_lag",detail=measurement["out_of_sync"])
        if measurement["inconclusive"] or not measurement["windows"]:
            review.append(dict(issue="inconclusive_audio_windows"))
    else:
        review.append(dict(issue="no_audio_reference"))
    picture_rows=check_pictures(program,data,v1,tl,media,float(fps)) if pictures else []
    for pic in picture_rows:
        if pic.get("review"):
            review.append(dict(beat_id=pic["beat_id"],issue=pic["review"]))
    return dict(picture_samples=picture_rows,status="FAIL" if issues else ("REVIEW" if review else "PASS"),
        scope="Draft timing, selected media ranges, optional frame samples and waveform lag. Does not certify the meaning of shots or lip sync.",
        fps=str(fps),actual_frames=frames,expected_frames=expected,timeline_ms=total/1000,
        encoded_audio_ms=round(float(info["audio"]["duration"])*1000,3),shots=len(v1),
        checked_video_ranges=checked, voice_ranges_ms=ranges,
        audio_segments={k:len(t) for k,t in tracks.items() if k.startswith("A")},
        issues=issues,review=review,comparison=measurement,playback=playback_rows)


if __name__=="__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    for k in ("draft","program","solved","vault","out"):
        parser.add_argument("--"+k,type=Path,required=True)
    group=parser.add_mutually_exclusive_group()
    group.add_argument("--reference",type=Path)
    group.add_argument("--compare-slices",action="store_true")
    parser.add_argument("--pictures",action="store_true",help="Match a decoded frame per beat with the selected draft media.")
    parser.add_argument("--tolerance",type=float,default=40)
    args=parser.parse_args()
    if not 0<args.tolerance<=1000:
        parser.error("Tolerance must be in the interval (0,1000] ms")
    out=args.out
    del args.out
    if any(p and out.resolve()==p.resolve() for p in (args.solved,args.program,args.vault,args.reference,args.draft/"draft_content.json")):
        parser.error("Report cannot overwrite an input")
    report=clock_report(**vars(args))
    out.parent.mkdir(exist_ok=True,parents=True)
    out.write_text(json.dumps(report,ensure_ascii=False,indent=2),encoding="utf-8")
    print(json.dumps({k:v for k,v in report.items() if k not in ("playback","comparison","picture_samples")}))
    if report["comparison"]:
        print(json.dumps({k:v for k,v in report["comparison"].items() if k not in ("windows","inconclusive")}))
    raise SystemExit(1 if report["issues"] else 0)
