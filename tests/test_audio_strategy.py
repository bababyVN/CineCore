from pathlib import Path
import json, subprocess, sys, tempfile

ROOT=Path(__file__).resolve().parents[1]
W=ROOT/"workers"/"audio_strategy.py"

def test_audio_strategy():
 with tempfile.TemporaryDirectory() as d:
  p=Path(d); src=p/"fixture.mp4"; out=p/"audio.json"
  subprocess.run(["ffmpeg","-nostdin","-v","error","-y","-f","lavfi","-i","color=c=navy:s=320x180:r=24",
                  "-f","lavfi","-i","sine=frequency=440:sample_rate=48000","-t","2",
                  "-c:v","libx264","-pix_fmt","yuv420p","-c:a","aac",src],check=True)
  r=subprocess.run([sys.executable,str(W),"--input",str(src),"--out",str(out)],check=True,text=True,capture_output=True)
  x=json.loads(out.read_text())
  assert x["recommended_path"]=="source_control_candidate"
  assert x["source_control"]["available"] and x["hybrid"]["allowed"]
  silent=p/"silent.mp4"
  subprocess.run(["ffmpeg","-nostdin","-v","error","-y","-f","lavfi","-i","color=c=black:s=320x180:r=24",
                  "-t","1","-c:v","libx264","-pix_fmt","yuv420p",silent],check=True)
  z=p/"silent.json"
  subprocess.run([sys.executable,str(W),"--input",str(silent),"--out",str(z)],check=True)
  assert json.loads(z.read_text())["recommended_path"]=="production_mix"
 print("PASS audio strategy production_mix/source_control_candidate routing")

if __name__=="__main__":test_audio_strategy()
