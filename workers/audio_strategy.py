"""Choose a sound path before an agent edits a picture.

This is intentionally a signal-level gate. It never invents a voice or claims to
separate dialogue from music. If a supplied video has a coherent premix, the
cheapest high-ROI choice is to retain it as source_control and compare any
replacement against it.
"""
from __future__ import annotations
import argparse, json, math, subprocess
from pathlib import Path

import numpy as np

def _probe(path: Path) -> dict:
    return json.loads(subprocess.check_output([
        "ffprobe","-v","error","-show_entries",
        "format=duration:stream=codec_type,channels,sample_rate,channel_layout",
        "-of","json",str(path)
    ], text=True))

def _signal(path: Path) -> tuple[float, float, float, float]:
    raw = subprocess.check_output([
        "ffmpeg","-nostdin","-v","error","-i",str(path),"-vn",
        "-ac","2","-ar","16000","-f","f32le","pipe:1"
    ])
    if not raw:
        return 0.0, 1.0, -120.0, 0.0
    y=np.frombuffer(raw,dtype=np.float32)
    y=y[:len(y)//2*2].reshape(-1,2)
    if len(y)==0:
        return 0.0, 1.0, -120.0, 0.0
    rms=float(np.sqrt(np.mean(y*y))+1e-12)
    db=20*math.log10(rms)
    step=1600
    blocks=y[:len(y)//step*step].reshape(-1,step,2)
    brms=np.sqrt(np.mean(blocks*blocks,axis=(1,2))+1e-12) if len(blocks) else np.array([rms])
    silence=float(np.mean(brms < 10**(-45/20)))
    corr=float(np.corrcoef(y[:,0],y[:,1])[0,1]) if np.std(y[:,0])>1e-8 and np.std(y[:,1])>1e-8 else 1.0
    side=float(np.sqrt(np.mean(((y[:,0]-y[:,1])*.5)**2))+1e-12)
    side_db=20*math.log10(side)
    return float(len(y)/16000), silence, db, corr

def analyze(path: Path) -> dict:
    path=path.resolve(strict=True)
    info=_probe(path)
    streams=info.get("streams",[])
    audio=[s for s in streams if s.get("codec_type")=="audio"]
    video=[s for s in streams if s.get("codec_type")=="video"]
    duration=float(info.get("format",{}).get("duration") or 0)
    if not audio:
        return {
            "schema":1,"input":str(path),"source_is_video":bool(video),
        "source_has_audio":False,"duration_s":round(duration,3),
            "recommended_path":"production_mix","audio_clock":"script_or_approved_voice",
            "production_path":{"voice":"approved_recording_or_local_voice_model","music":"approved_song_or_local_score","sfx":"observed_or_licensed_event_locked_sample","room_tone":"source_or_local_room_tone"},
            "source_control":{"available":False},"hybrid":{"allowed":False},
            "analysis_quality":"signal_only","human_audition_required":True,
            "coherence_not_established_by_signal":True,
            "next":["supply an approved voice or TXT","add reviewed music and SFX as separate layers"]
        }
    measured,silence,db,corr=_signal(path)
    coherent=bool(video) and measured>0.1
    rec="source_control_candidate" if coherent else "production_mix"
    return {
        "schema":1,"input":str(path),"source_is_video":bool(video),
        "source_has_audio":True,"duration_s":round(max(duration,measured),3),
        "stream":{"channels":audio[0].get("channels"),"sample_rate":audio[0].get("sample_rate"),"layout":audio[0].get("channel_layout")},
        "measured":{"decoded_duration_s":round(measured,3),"rms_dbfs":round(db,2),
                    "silence_ratio":round(silence,4),"stereo_correlation":round(corr,4)},
        "recommended_path":rec,"audio_clock":"source_premix" if rec=="source_control_candidate" else "script_or_approved_voice",
        "production_path":{"voice":"preserve_approved_source_or_record_local_voice","music":"preserve_approved_source_or_select_local_score","sfx":"preserve_observed_source_or_add_licensed_event_locked_sfx","room_tone":"preserve_source_or_fill_from_local_room_tone"},
        "source_control":{"available":True,"requires_user_or_project_approval":True,"preserve":["narration","music","effects","room_tone","pauses"],
                          "reason":"A supplied video contains audio, but signal analysis cannot establish that it is an approved premix."},
        "creative_gate":{"reference_audio":str(path),"max_reference_correlation":0.94,
                         "max_stereo_correlation":0.98,"min_nonvoice_roles":3,"min_pause_windows":3},
        "txt_independent":{"allowed":True,"reason":"Use for portability or when replacing a missing/approved layer."},
        "hybrid":{"allowed":True,"requires":["explicit layer list","before_after audition","speech headroom check"]},
        "analysis_quality":"signal_only","human_audition_required":True,
        "coherence_not_established_by_signal":True,
        "next":["render source_control first","compare txt_independent against the control",
                "choose hybrid only for named replacement layers"]
    }

def main() -> int:
    ap=argparse.ArgumentParser()
    ap.add_argument("--input",type=Path,required=True)
    ap.add_argument("--out",type=Path,required=True)
    args=ap.parse_args()
    result=analyze(args.input)
    args.out.parent.mkdir(parents=True,exist_ok=True)
    args.out.write_text(json.dumps(result,indent=2,ensure_ascii=False),encoding="utf8")
    print(json.dumps(result,ensure_ascii=False))
    return 0

if __name__=="__main__":
    raise SystemExit(main())
