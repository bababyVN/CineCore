"""Small executable contract for the frame-accurate workprint worker."""
from __future__ import annotations
import hashlib, json, subprocess
import sys, tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
WORKER = ROOT / "workers" / "studio_reel.py"

def digest(path):
 h=hashlib.sha256()
 with path.open("rb") as f:
  for b in iter(lambda:f.read(1<<16),b""): h.update(b)
 return h.hexdigest()

def run():
 with tempfile.TemporaryDirectory() as d:
  p=Path(d)
  src=p/"clip.mp4"
  subprocess.run(["ffmpeg","-v","error","-y","-f","lavfi","-i","color=c=navy:s=320x180:r=24",
                  "-t","2","-c:v","libx264","-pix_fmt","yuv420p",src],check=True)
  plan={"schema":1,"fps":24,"frames":24,"assets":{"clip.mp4":{
      "sha256":digest(src),"review":True,"source":"local fixture","picture_from_us":0}},
      "cuts":[{"at":0,"asset":"clip.mp4","in_us":0,"why":"one observed fixture"}],
      "sound":None}
  plan_path=p/"plan.json";plan_path.write_text(json.dumps(plan),encoding="utf-8")
  out=p/"out"
  r=subprocess.run([sys.executable,str(WORKER),"--plan",str(plan_path),"--out-dir",str(out),
                    "--mode","low"],text=True,capture_output=True,check=True)
  report=json.loads(r.stdout)
  assert report["status"]=="WORKPRINT" and report["frames"]==24 and report["sound_mode"]=="none"
  assert json.loads((out/"decisions.json").read_text())["review"]["cuts"]==1
  plan["assets"]["clip.mp4"]["picture_from_us"]=1_000_000
  plan_path.write_text(json.dumps(plan),encoding="utf-8")
  bad=subprocess.run([sys.executable,str(WORKER),"--plan",str(plan_path),"--out-dir",str(p/"bad"),
                      "--mode","low"],text=True,capture_output=True)
  assert bad.returncode and "in_us" in bad.stderr
  print("PASS studio_reel frame count, digest, provenance and boundary guard")

if __name__=="__main__":
 run()

