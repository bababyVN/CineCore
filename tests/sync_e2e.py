"""Offline timing regression with neighboring colors and two negative controls.

Run python tests/sync_e2e.py --cli target/release/cinecore.exe
"""
import argparse
import json
from pathlib import Path
import subprocess
import tempfile
import wave
import xml.etree.ElementTree as ET

import numpy as np
from golden_e2e import load, run, save, ROOT


def fixture(cli, folder):
    video, voice = folder/"neighbor.mp4", folder/"voice.wav"
    # Red handles and tail, green from .8s to 2s, blue from 2s to 3.5s.
    # A one second pre-roll or even one extra frame in shot 2 is visible.
    run("ffmpeg","-loglevel","error","-y","-f","lavfi","-i",
        "color=red:s=640x360:d=8:r=30,drawbox=0:0:iw:ih:color=lime:t=fill:enable='between(n,24,59)',"
        "drawbox=0:0:iw:ih:color=blue:t=fill:enable='between(n,60,104)'",
        "-pix_fmt","yuv420p","-c:v","libx264",video)
    rng=np.random.default_rng(400)
    speech=rng.integers(-7400,7400,48000*6,dtype="<i2")
    with wave.open(str(voice),"wb") as wav:
        wav.setparams((1,2,48000,len(speech),"NONE",""))
        wav.writeframes(speech.tobytes())
    script=folder/"script.srt"
    script.write_text("\n\n".join(f"{i+1}\n00:00:0{2*i},000 --> 00:00:0{2*i+2},000\n{word}"
                         for i,word in enumerate(["Green","Blue","Red"])),encoding="utf-8")
    p=folder/"project"
    run(cli,"init","--project-dir",p,"--title","Sync","--topic","colors","--voice",voice,"--srt",script)
    plan=load(p/"blueprint.json")
    solved, vault=p/"solved.json",p/"vault.json"
    atoms=[]
    cuts=[]
    for i,(lo,hi,offset) in enumerate([(0,2000,800),(2000,3500,0),(4000,7000,500)]):
        atom_id=f"s{i}"
        atoms.append(dict(atom_id=atom_id,source_id="film",source_title="colors",uri=str(video),
                          kind="video",phase="now",start_ms=lo,end_ms=hi,clean=True,width=640,height=360))
        n=plan["nodes"][i]
        # 2.15s is exactly 64.5 frames. Share rounding with XML and OTIO.
        n.update(start_ms=[0,2150,4150][i],end_ms=[2150,4150,6000][i],tier="broll",
                 speed=.5 if i==0 else 1.,post_pause_ms=800 if i==0 else 0,
                 lower_third_label="",is_title_card=False,is_hook=False)
        cuts.append(dict(node=n,chosen_atom_id=atom_id,best_in_offset_ms=offset))
    plan.update(nodes=cuts,cartridge_name="top15_docu",premixed=True)
    save(solved,plan)
    save(vault,dict(topic="colors",model_id="offline",atoms=atoms))
    inputs=["--solved",solved,"--vault",vault]
    run(cli,"export",*inputs,"--out-dir",p/"export","--drafts-root",p/"drafts",
        "--draft-name","fixture","--max-render",0,"--export-xml")
    preview=p/"review.mp4"
    run(cli,"preview-render",*inputs,"--out",preview,"--fps",30,"--height",360,"--no-hud")
    qc=p/"review.json"
    run(cli,"sync-check",*inputs,"--reference",voice,"--program",preview,"--pictures","--out",qc)
    report=load(qc)
    assert not report["issues"], report["issues"]
    assert report["voice_ranges_ms"]==[[0,0,6000]]
    assert [r["source_start_ms"] for r in report["playback"]]==[800,2000,4500]
    assert [r["rate"] for r in report["playback"]]==[.5,.75,1.]
    assert len(report["comparison"]["windows"])==3 and report["comparison"]["max_abs_lag_ms"]<=1
    assert len(report["picture_samples"])==3 and not any("review" in r for r in report["picture_samples"])
    raw=subprocess.check_output(["ffmpeg","-v","error","-i",str(preview),"-vf",
        "crop=96:96,scale=1:1","-an","-pix_fmt","rgb24","-f","rawvideo","-"])
    colors=np.frombuffer(raw,dtype=np.uint8).reshape(-1,3).argmax(axis=1)
    assert list(colors)==[1]*65+[2]*60+[0]*55, list(colors)
    tree=ET.parse(p/"export"/"timeline.xml")
    clips=tree.findall("./sequence/media/video/track/clipitem")
    assert [int(c.findtext("start")) for c in clips]==[0,65,125]
    assert [int(c.findtext("in")) for c in clips]==[24,60,135]
    assert [float(c.findtext("filter/effect/parameter/value")) for c in clips[:2]]==[50.,75.]
    otio=load(p/"export"/"timeline.otio")["tracks"]["children"][0]["children"]
    assert [c["source_range"]["duration"]["value"] for c in otio]==[65,60,55]
    assert [c["effects"][0]["time_scalar"] for c in otio[:2]]==[.5,.75]
    lag=p/"late.mp4"
    run("ffmpeg","-loglevel","error","-y","-i",preview,"-c:v","copy","-c:a","aac",
        "-af","adelay=800:all=1,atrim=end=6",lag)
    rc=subprocess.run([cli,"sync-check",*inputs,"--reference",voice,"--program",lag],
                      cwd=ROOT,capture_output=True,timeout=90)
    assert rc.returncode!=0
    metric=load(p/"late.sync.json")["comparison"]
    assert 1 in metric["out_of_sync"] and abs(metric["max_abs_lag_ms"]-800)<2, metric
    wrong=p/"wrong.mp4"
    run("ffmpeg","-loglevel","error","-y","-i",preview,"-c:a","copy","-vf","negate",wrong)
    run(cli,"sync-check",*inputs,"--reference",voice,"--program",wrong,"--pictures")
    negative=load(p/"wrong.sync.json")
    assert negative["status"]=="REVIEW" and sum("review" in r for r in negative["picture_samples"])==3
    print("PASS 180 frames, A1 continuity, 0.50x/0.75x/1x, half-frame rounding, XML/OTIO, 800ms lag and wrong-picture controls")


if __name__=="__main__":
    parser=argparse.ArgumentParser()
    parser.add_argument("--cli",type=Path,required=True)
    args=parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="cinecore sync ") as temp:
        fixture(args.cli.resolve(),Path(temp))
