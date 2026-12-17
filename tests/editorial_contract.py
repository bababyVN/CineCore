"""Check the JSON-only command and its MCP adapter. Inputs are text fixtures."""
from __future__ import annotations
import os
import json
from pathlib import Path
import subprocess
import tempfile
import sys

ROOT=Path(__file__).resolve().parents[1]


def run(binary):
    def invoke(*flags, expect=0):
        proc=subprocess.run([str(binary), "edit-plan", *map(str,flags)], cwd=ROOT,
                            encoding="utf-8", capture_output=True, timeout=20)
        assert proc.returncode==expect, (proc.returncode, proc.stderr)
        return json.loads(proc.stdout) if proc.stdout.strip() else None

    def mcp(*queries):
        lines="".join(json.dumps(dict(jsonrpc="2.0", id=i, method=method, params=params))+"\n"
                      for i,(method,params) in enumerate(queries))
        proc=subprocess.run(["node", "mcp/cinecore-mcp.mjs"],cwd=ROOT,input=lines,
                            env=dict(os.environ, CINECORE_BIN=str(binary)), encoding="utf-8",
                            capture_output=True, timeout=30,check=True)
        return {row["id"]:row["result"] for row in map(json.loads,proc.stdout.splitlines())}

    with tempfile.TemporaryDirectory(prefix="cinecore-editorial-contract-") as root:
        path=Path(root)
        def fixture(name,obj):
            p=path/(name+".json")
            p.write_text(json.dumps(obj,ensure_ascii=False),encoding="utf-8")
            return p
        node=dict(id=8,start_ms=0,end_ms=2400,narration="Họ đóng cửa.",
                  words=[dict(word=w,start_ms=t,end_ms=t+150) for w,t in [("Họ",140),("đóng",750),("cửa",1320)]],
                  direction=dict(role="action",must_show=["door"],
                                 sync=dict(phrase="đóng",event="door closes",lead_ms=100)))
        bp=dict(project_name="Test", video_title="Script", nodes=[node])
        script=fixture("script",bp)
        stored=script.read_bytes()
        tag=lambda text,ms:dict(label=text,at_ms=ms,source="editor")
        take=dict(atom_id="a1",source_id="s",source_title="Door",start_ms=4500,end_ms=9200,
                  uri="",kind="video",phase="then",observations=[tag("door",None),tag("door closes",1950)])
        catalog=fixture("metadata",dict(topic="test",model_id="none",atoms=[take]))
        solved=fixture("timeline",dict(bp,cartridge_name="test",nodes=[dict(node=node,chosen_atom_id="a1")]))
        report=invoke("--blueprint",script,"--vault",catalog,"--recording-ms",2400,"--strict")
        assert report["status"]=="ready_for_selection" and report["beats"][0]["eligible_takes"]==1
        result=invoke("--solved",solved,"--vault",catalog,"--recording-ms",2400,"--strict")
        beat=result["beats"][0]
        assert (beat["spoken_at_ms"],beat["action_at_ms"],beat["source_in_us"],beat["source_out_us"])==(750,650,5800000,8200000)
        assert result["status"]=="ready_for_edit" and beat["similarity"] is None
        reaction=dict(id=9,narration="",start_ms=2400,end_ms=4000,direction=dict(role="reaction",cause_beat=8))
        pair=fixture("pair",dict(bp,cartridge_name="test",nodes=[dict(node=node,chosen_atom_id="a1"),dict(node=reaction,chosen_atom_id="a2")]))
        samples=[dict(at_ms=t,expression="still" if t<500 else "smile",composition="portrait_closeup",
                      tone="unknown",margin=0,similarity=0) for t in (100,300,600,900)]
        def pair_report(origin):
            other=dict(take,atom_id="a2",start_ms=0,end_ms=1600,source_origin_ms=origin,story_samples=samples,observations=[])
            both=fixture("both",dict(topic="test",model_id="none",atoms=[dict(take,scene_id="x"),dict(other,scene_id="x")]))
            return invoke("--solved",pair,"--vault",both)["beats"][1]
        assert "reversed_cause_8" in pair_report(0)["blockers"]
        later=pair_report(9000)
        assert later["cause_id"]==8 and not later["inferred_cause"] and later["continuity"]=="same_event"
        assert later["reading"]["performance"]["to"]=="smile"
        issue=invoke("--blueprint",script,"--recording-ms",3300,"--strict",expect=1)
        assert issue["status"]=="blocked" and issue["blocking_issues"]
        missing=fixture("missing",dict(bp,nodes=[dict(node,words=[])]))
        blocked=invoke("--blueprint",missing,"--strict",expect=1)
        assert blocked["blocked_beats"]==[8] and blocked["beats"][0]["action_at_ms"] is None
        invoke("--blueprint",script,"--out",script,expect=1)
        assert script.read_bytes()==stored
        query=lambda src:("tools/call",dict(name="cinecore_edit_plan",arguments=dict(blueprint=str(src),vault=str(catalog),recording_ms=2400,strict=True)))
        responses=mcp(("tools/list",{}),query(script),query(missing))
        tools={t["name"]:t for t in responses[0]["tools"]}
        assert tools["cinecore_edit_plan"]["annotations"]["readOnlyHint"]
        assert not responses[1]["isError"] and responses[2]["isError"]
        assert json.loads(responses[1]["content"][0]["text"])==report
        assert json.loads(responses[2]["content"][0]["text"])["blocked_beats"]==[8]
        assert all(p.suffix==".json" for p in path.rglob("*"))
        folder=path/"agent"
        ix=fixture("hunt",dict(mode="local",candidates=[dict(candidate_id="d",query="door",provider="fixture",kind="video",title="door",media_url="signed-secret",origin_packs=["beat_8"])]))
        job=("tools/call",dict(name="cinecore_agent_folder",arguments=dict(blueprint=str(missing),agent_dir=str(folder),hunt_index=str(ix))))
        res=mcp(job,job)
        # Concurrent callers can finish in either order. Exactly one owns the folder.
        assert sum(bool(r["isError"]) for r in res.values())==1,res
        winner=next(r for r in res.values() if not r["isError"])
        short=json.loads(winner["content"][0]["text"])
        assert short["account_quota"]["cloud_model_calls_allowed"]==0 and short["first"][0][:2]==[0,8]
        assert (folder/"START.md").is_file()
        record=json.loads((folder/"beats/8.json").read_text(encoding="utf8"))
        assert record["candidate_count"]==1 and record["search_index"]==0 and record["beat"]["blockers"]
        assert "signed-secret" not in str(record)
        planned=json.loads((folder/"search.json").read_text(encoding="utf8"))
        assert planned[0]["selection"]["duration_ms"]==2400
        local=fixture("local",dict(topic="test",model_id="none",atoms=[dict(take,
            dialogue_spans=[dict(start_ms=50,end_ms=500,text="before"),
                            dict(start_ms=1500,end_ms=2000,text="inside"),
                            dict(start_ms=4000,end_ms=4300,text="after")],
            audio_spans=[dict(start_ms=1300,end_ms=1800,tags=["inside"],rms_db=-24,clipped_fraction=0),
                         dict(start_ms=4000,end_ms=4500,tags=["outside"],rms_db=-80,clipped_fraction=0)])]))
        measured=path/"measured"
        invoke("--solved",solved,"--vault",local,"--agent-dir",measured,"--recording-ms",2400)
        sound=json.loads((measured/"beats/8.json").read_text(encoding="utf8"))["source"]["sound_in_selection"]
        assert sound["tags"]==["inside"] and sound["transcript"]=="inside" and sound["measured_ms"]==500 and sound["quiet_ms"]==0
        tone=lambda at,label:dict(at_ms=at,tone=label,margin=0.04,similarity=0.16,composition="medium_shot")
        bank=fixture("tones",dict(topic="test",model_id="none",atoms=[dict(take,story_samples=[
            tone(50,"sad_melancholic"),tone(500,"sad_melancholic"),
            tone(1500,"joyful_warm"),tone(2200,"joyful_warm")])]))
        contrast=fixture("tone_conflict",dict(bp,cartridge_name="test",nodes=[dict(node=dict(node,mood="sad"),chosen_atom_id="a1")]))
        report=invoke("--solved",contrast,"--vault",bank,"--recording-ms",2400,"--strict",expect=1)
        assert report["beats"][0]["reading"]["tone"]=="joyful_warm"
        assert "check_emotional_contrast" in report["beats"][0]["review"]
        other=path/"selected"
        ready=invoke("--solved",solved,"--vault",catalog,"--agent-dir",other,"--cartridge",ROOT/"plugins/top15_docu/cartridge.toml","--recording-ms",2400)
        assert ready["cue_sheets"] and all((other/n).is_file() for n in ["sound.json","graphics.json"])
        detail=json.loads((other/"beats/8.json").read_text(encoding="utf8"))
        assert detail["edit"]["protect_picture"] and detail["edit"]["action_ms"]==650
        assert detail["edit"]["transition"]=="open" and not detail["edit"]["allow_accent"]
        soundplan=json.loads((other/"sound.json").read_text(encoding="utf8"))
        assert any(c["start_ms"]==510 and c["end_ms"]==1010 and c["reason"]=="action_detail" for c in soundplan["bgm_segments"])
        hero=dict(node,tier="hero",direction={},mood="tense")
        timeline=fixture("hero",dict(bp,voice_path="reference",cartridge_name="test",nodes=[dict(node=hero,chosen_atom_id="a1")]))
        stress=dict(voice_path="reference",duration_ms=2400,frame_ms=20,median_speech_db=-22,
                    emphasis_peaks=[dict(time_ms=1410,peak_db=-8,delta_db=14)])
        def plan_hero(name,profile):
            output=path/name
            opts=dict(solved=str(timeline),agent_dir=str(output),vault=str(catalog),recording_ms=2400,
                      prosody=str(fixture(name+"_stress",profile)),cartridge=str(ROOT/"plugins/top15_docu/cartridge.toml"))
            return mcp(("tools/call",dict(name="cinecore_agent_folder",arguments=opts)))[0],output
        result,folder=plan_hero("accent",stress)
        assert not result["isError"],result
        cue=json.loads((folder/"beats/8.json").read_text(encoding="utf8"))
        assert {"push_peak_ms":1410} in cue["accents"],cue
        rejected,folder=plan_hero("wrong_clock",dict(stress,duration_ms=4800))
        assert rejected["isError"] and not folder.exists()
        assert script.read_bytes()==stored
        print(f"JSON command and MCP agree, {len(tools)} tools, line at {beat['spoken_at_ms']}ms, action at {beat['action_at_ms']}ms, missing timing blocked")


if __name__=="__main__":
    run(Path(sys.argv[1]).resolve())
