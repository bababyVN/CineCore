"""Re-evaluate legacy subtitle and speech flags on actual local frames. Always write a separate vault."""
import argparse
from collections import defaultdict
from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
import cv2
from analyze.motion_physics import (_load_face_cascade, _load_profile_and_hog,
    detect_burned_subs_and_pip, speech_face_risk, local_face_detector, visible_face)


def inspect_source(item):
    uri, rows = item
    cap = cv2.VideoCapture(uri, cv2.CAP_FFMPEG, [cv2.CAP_PROP_N_THREADS, 1])
    front = _load_face_cascade()
    side, _ = _load_profile_and_hog()
    changes = []
    try:
        for a, speech in sorted(rows, key=lambda row: row[0]["start_ms"]):
            low, high = a["start_ms"], a["end_ms"]
            frames = []
            for f in (.08, .29, .5, .71, .92):
                if not cap.isOpened():
                    break
                at = low + (high - low)*f
                cap.set(cv2.CAP_PROP_POS_MSEC, at)
                ok, image = cap.read()
                if ok and abs(cap.get(cv2.CAP_PROP_POS_MSEC)-at) < 160:
                    frames.append(cv2.resize(image,(640,360),interpolation=cv2.INTER_AREA))
            row = {"atom":a["atom_id"]}
            if len(frames) != 5 or high <= low:
                row["unreadable"] = True
                changes.append(row)
                continue
            if a.get("has_burned_subs"):
                subs, _ = detect_burned_subs_and_pip(frames, None)
                if not subs:
                    row["old_caption_flag_cleared"] = True
                    a["has_burned_subs"] = False
            if speech == "confirm" and visible_face(frames, local_face_detector()):
                row["face_risk_restored"] = True
                a["has_lip_flap"] = True
                a["audio_tags"] = [t for t in a.get("audio_tags",[]) if t!="speech_without_detected_face"]
            elif speech == "check" and not speech_face_risk(frames, front, side):
                a["has_lip_flap"] = False
                a["audio_tags"] = list(dict.fromkeys(["dialogue_active","speech_without_detected_face",
                                                      *a.get("audio_tags",[])]))
                row["speech_no_face_detected"] = True
            if len(row)>1:
                changes.append(row)
    finally:
        cap.release()
    print(Path(uri).name, len(rows), "checked", len(changes), "flag changes or unreadable", flush=True)
    return changes


def recheck(data, verify_speech, threads, confirm=False):
    if confirm and local_face_detector() is None:
        raise RuntimeError("--confirm requires the optional local facenet-pytorch detector")
    if verify_speech or confirm:
        local_face_detector()
    if verify_speech and _load_face_cascade() is None:
        raise RuntimeError("Speech review needs OpenCV with face cascades. Use the project requirements (OpenCV 4.x).")
    groups = defaultdict(list)
    for a in data["atoms"]:
        if not a.get("clean") or a.get("kind")!="video" or not a.get("uri"):
            continue
        speech = None
        if confirm and "speech_without_detected_face" in a.get("audio_tags",[]):
            speech = "confirm"
        elif verify_speech and a.get("has_lip_flap") and a.get("transcript","").strip():
            speech = "check"
        if not (a.get("has_burned_subs") or speech):
            continue
        if not Path(a["uri"]).is_file():
            continue
        groups[a["uri"]].append((a,speech))
    cv2.setNumThreads(1)
    with ThreadPoolExecutor(max_workers=max(1,min(4,threads))) as pool:
        changes = [r for group in pool.map(inspect_source,groups.items()) for r in group]
    return dict(checked=sum(map(len,groups.values())),changes=changes,
                note="Speech flags use sampled face presence. Review potential false negatives manually.")


if __name__ == "__main__":
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--vault",required=True,type=Path)
    p.add_argument("--out",required=True,type=Path)
    p.add_argument("--report",required=True,type=Path)
    p.add_argument("--speech",action="store_true",help="Reassess speech inferred from a source transcript.")
    p.add_argument("--confirm",action="store_true",help="Recheck old no-face decisions with a local second detector.")
    p.add_argument("--threads",type=int,default=2)
    args=p.parse_args()
    if len({args.vault.resolve(),args.out.resolve(),args.report.resolve()})!=3:
        p.error("Input, output and change report must be different files")
    data=json.loads(args.vault.read_text(encoding="utf-8-sig"))
    report=recheck(data,args.speech,args.threads,args.confirm)
    for path, obj in ((args.out,data),(args.report,report)):
        path.parent.mkdir(parents=True,exist_ok=True)
        path.write_text(json.dumps(obj,ensure_ascii=False,indent=2),encoding="utf-8")
    print(report["checked"],"reviewed",len(report["changes"]),"flag changes or unreadable")
