"""Build a local, short, time-coded review proxy preserving audio/video sync."""
import subprocess


def build_reel(video, windows, output):
    if not 1 <= len(windows) <= 5:
        raise ValueError("Expected the hook and up to four additional windows")
    cmd = ["ffmpeg", "-v", "error", "-y"]
    filters, inputs = [], []
    audio = windows[0]["audio"]["has_audio"]
    for i, w in enumerate(windows):
        start = w["start_ms"]
        length = w["end_ms"] - start
        if not 0 < length <= (5000 if i else 30000):
            raise ValueError("Outside the review duration budget")
        cmd += ["-ss", str(start/1000), "-t", str(length/1000), "-i", str(video)]
        filters.append(f"[{i}:v]setpts=PTS-STARTPTS,scale=-2:480,fps=15,"
                       f"drawtext=text='SOURCE +{start} ms':x=16:y=16:fontsize=18:fontcolor=white:box=1:boxcolor=black@0.6[v{i}]")
        inputs.append(f"[v{i}]")
        if audio:
            filters.append(f"[{i}:a]asetpts=PTS-STARTPTS[a{i}]")
            inputs.append(f"[a{i}]")
    filters.append("".join(inputs)+f"concat=n={len(windows)}:v=1:a={int(audio)}[v]"+("[a]" if audio else ""))
    dest = output / "targeted.mp4"
    cmd += ["-filter_complex", ";".join(filters), "-map", "[v]"]
    if audio:
        cmd += ["-map", "[a]", "-c:a", "aac"]
    cmd += ["-c:v", "libx264", "-pix_fmt", "yuv420p", "-crf", "25", "-preset", "veryfast", str(dest)]
    subprocess.run(cmd, timeout=180, check=True)
    return dest
