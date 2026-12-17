from __future__ import annotations

if __package__ and "." in __package__:
    from ..model_policy import remote_model
else:
    from model_policy import remote_model

from PIL import Image
from collections import defaultdict
from pathlib import Path
from transformers import AutoModel, AutoProcessor
import base64
import cv2
import gc
import importlib.util
import json
import numpy as np
import os
import subprocess
import sys
import tempfile
import torch
import torch.nn.functional as F
import urllib.request

from .motion_physics import speech_face_risk, _detect_subject_center_and_gaze, _load_face_cascade, _load_profile_and_hog, _read_wav_as_float32, analyze_micro_editing_signals, analyze_safe_crop, compute_flat_banner_ratio, compute_optical_flow_direction, compute_phash, compute_visual_cinematography, detect_letterbox_and_corner_bug, estimate_shot_size, timed_audio_evidence, sample_stream_window_in_ram, save_three_frame_strip
from .vision_embed import run_5d_scene_card_probes
from .visual_samples import pack_samples, source_offset_ms, reaction_offsets
from .topic_gate import apply_semantic_topic_gate

def analyze_atoms(atoms_path: Path, out_path: Path, thumbs_dir: Path, model_id: str, no_whisper: bool, topic: str = "") -> None:
    atoms: list[dict] = json.loads(atoms_path.read_text(encoding="utf-8"))
    if not atoms:
        out_path.write_text("[]", encoding="utf-8")
        return

    thumbs_dir.mkdir(parents=True, exist_ok=True)
    device = "cuda" if torch.cuda.is_available() else "cpu"

    # Stage 1: faster-whisper ONCE per unique local video WITHOUT sidecar .srt, then unload before SigLIP2
    source_segments: dict[str, list[tuple[int, int, str]]] = {}
    source_audio_rms: dict[str, np.ndarray] = {}
    has_sidecar_srt = {
        a["uri"]: bool(a.get("uri")) and Path(a["uri"]).with_suffix(".srt").is_file()
        for a in atoms
        if a.get("kind") == "video" and a.get("uri")
    }
    if not no_whisper:
        unique_videos = sorted(
            {
                a["uri"]
                for a in atoms
                if a.get("kind") == "video"
                and a.get("uri")
                and Path(a["uri"]).is_file()
                and not has_sidecar_srt.get(a["uri"], False)
            }
        )
        if unique_videos:
            from faster_whisper import WhisperModel
            compute_type = "float16" if device == "cuda" else "int8"
            w_model = WhisperModel("small", device=device, compute_type=compute_type)
            with tempfile.TemporaryDirectory(prefix="cc_whisper_") as tmpd:
                for vi, vpath in enumerate(unique_videos):
                    segs: list[tuple[int, int, str]] = []
                    try:
                        tmp_wav = Path(tmpd) / f"src_{vi:03d}.wav"
                        subprocess.run(
                            ["ffmpeg", "-hide_banner", "-loglevel", "error", "-y", "-i", vpath, "-vn", "-ac", "1", "-ar", "16000", str(tmp_wav)],
                            check=True,
                        )
                        audio_np = _read_wav_as_float32(tmp_wav)
                        if audio_np.size > 0:
                            source_audio_rms[vpath] = audio_np
                            segments, _ = w_model.transcribe(audio_np, beam_size=1, vad_filter=True)
                            for seg in segments:
                                txt = (seg.text or "").strip()
                                if txt:
                                    segs.append((int(seg.start * 1000), int(seg.end * 1000), txt))
                    except Exception as exc:
                        print(f"whisper warn {Path(vpath).name}: {exc}", flush=True)
                    source_segments[vpath] = segs
            del w_model
            gc.collect()
            if device == "cuda":
                torch.cuda.empty_cache()

    # Map transcript & lip-flap onto each local video atom (skip virtual sprite atoms which carry transcript already)
    for a in atoms:
        if a.get("kind") != "video":
            a["has_lip_flap"] = False
            a["transcript"] = ""
            continue
        if not a.get("uri"):
            continue
        if has_sidecar_srt.get(a["uri"], False):
            continue
        if a["uri"] not in source_segments:
            continue
        segs = source_segments[a["uri"]]
        a["dialogue_spans"] = []
        s_ms, e_ms = int(a.get("start_ms", 0)), int(a.get("end_ms", 0))
        dur = max(1, e_ms - s_ms)
        overlap_ms = 0
        texts: list[str] = []
        for ts, te, txt in segs:
            ov = min(e_ms, te) - max(s_ms, ts)
            if ov > 0:
                overlap_ms += ov
                texts.append(txt)
                a["dialogue_spans"].append(dict(text=txt, start_ms=max(ts, s_ms)-s_ms,
                                                end_ms=min(te, e_ms)-s_ms, partial=ts < s_ms or te > e_ms))
        a["transcript"] = " ".join(texts).strip()
        a["has_lip_flap"] = (overlap_ms / float(dur)) >= 0.35
        apcm = source_audio_rms.get(a["uri"])
        if apcm is not None and apcm.size > 0:
            i0 = max(0, min(apcm.size - 1, int(s_ms * 16)))
            i1 = max(i0 + 1, min(apcm.size, int(e_ms * 16)))
            rms = float(np.sqrt(np.mean(apcm[i0:i1] ** 2))) if i1 > i0 else 0.0
            a["audio_db"] = round(float(20.0 * np.log10(max(rms, 1e-4))), 2)

    # Stage 2: OpenCV multi-frame sampling (15%, 50%, 85%) for physics, CU/MS/WS, pHash & thumbs
    face_cascade = _load_face_cascade()
    profile_cascade, hog_person = _load_profile_and_hog()
    by_uri: dict[str, list[int]] = defaultdict(list)
    for idx, a in enumerate(atoms):
        by_uri[a["uri"]].append(idx)

    measured_offsets: dict[int, list[int | None]] = {}
    for atom in atoms:
        atom.pop("story_samples", None)
        atom.pop("visual_samples", None)
    sampled_pil_groups: list[list[Image.Image]] = [[] for _ in range(len(atoms))]
    peak_frame_rel_idx: dict[int, int] = {}
    sprite_cache: dict[str, np.ndarray] = {}

    for uri, idxs in by_uri.items():
        # Virtual Internet branch (0 MB MP4: YouTube sprite sheets, in-memory RAM stream:, OR frame JPEGs)
        if not uri:
            for idx in idxs:
                a = atoms[idx]
                spec = str(a.get("thumb_path", ""))
                frames_bgr: list[np.ndarray] = []
                if spec.startswith("sprite:") and "|" in spec:
                    sheet_str, rects_str = spec[len("sprite:"):].split("|", 1)
                    if sheet_str not in sprite_cache:
                        sprite_cache[sheet_str] = cv2.imread(sheet_str)
                    sheet_img = sprite_cache.get(sheet_str)
                    if sheet_img is None:
                        a["clean"] = False
                        continue
                    sh, sw = sheet_img.shape[:2]
                    for part in rects_str.split(";"):
                        nums = [int(v) for v in part.split(",") if v.strip().isdigit()]
                        if len(nums) != 4:
                            continue
                        rx, ry, rw, rh = nums
                        if rx >= sw or ry >= sh or rw <= 0 or rh <= 0:
                            continue
                        crop = sheet_img[ry:min(sh, ry + rh), rx:min(sw, rx + rw)]
                        if crop.size > 0:
                            frames_bgr.append(crop)
                elif spec.startswith("stream5:"):
                    frames_bgr = sample_stream_window_in_ram(
                        spec[len("stream5:"):],
                        int(a.get("start_ms", 0)),
                        int(a.get("end_ms", 5000)),
                        5,
                    )
                elif spec.startswith("stream:"):
                    frames_bgr = sample_stream_window_in_ram(
                        spec[len("stream:"):],
                        int(a.get("start_ms", 0)),
                        int(a.get("end_ms", 5000)),
                        3,
                    )
                elif spec and Path(spec).is_file():
                    img = cv2.imread(spec)
                    if img is not None:
                        frames_bgr.append(img)
                if not frames_bgr:
                    a["clean"] = False
                    continue

                grays = [cv2.resize(cv2.cvtColor(f, cv2.COLOR_BGR2GRAY), (160, 90)).astype(np.float32) / 255.0 for f in frames_bgr]
                luma = float(np.mean([g.mean() for g in grays]))
                if len(grays) >= 2:
                    diffs = [float(np.abs(grays[k + 1] - grays[k]).mean()) for k in range(len(grays) - 1)]
                    motion = float(np.mean(diffs))
                    peak_idx = min(len(frames_bgr) - 1, 1 + int(np.argmax(diffs)))
                else:
                    motion = 0.0
                    peak_idx = len(frames_bgr) // 2
                peak_frame_rel_idx[idx] = peak_idx
                mid_frm = frames_bgr[peak_idx]
                a["luma"] = round(luma, 4)
                a["motion_energy"] = round(motion, 4)
                a["motion_direction"] = compute_optical_flow_direction(frames_bgr)
                micro = analyze_micro_editing_signals(frames_bgr, face_cascade, profile_cascade, hog_person)
                a["cam_vec"] = micro["cam_vec"]
                a["eye_start"] = micro["eye_start"]
                a["eye_end"] = micro["eye_end"]
                a["gaze_dir"] = micro["gaze_dir"]
                a["action_curve"] = micro["action_curve"]
                a["shot_size"] = estimate_shot_size(mid_frm, face_cascade, profile_cascade, hog_person)
                a["phash"] = compute_phash(mid_frm)
                safe = analyze_safe_crop(frames_bgr, face_cascade, focal_xy=micro.get("eye_start"))
                a["letterbox_ratio"] = safe["letterbox_ratio"]
                a["has_corner_bug"] = safe["has_corner_bug"]
                a["has_burned_subs"] = safe["has_burned_subs"]
                a["has_streamer_pip"] = safe["has_streamer_pip"]
                a["crop_zoom"] = safe["crop_zoom"]
                a["crop_offset_x"] = safe["crop_offset_x"]
                a["crop_offset_y"] = safe["crop_offset_y"]
                a["overlay_cropped_out"] = safe["overlay_cropped_out"]
                flat_ratio = compute_flat_banner_ratio(mid_frm)
                a["flat_banner_ratio"] = round(flat_ratio, 4)
                starlit_space = luma >= 0.025 and (
                    int(mid_frm.max()) >= 140
                    or float(cv2.Laplacian(cv2.cvtColor(mid_frm, cv2.COLOR_BGR2GRAY), cv2.CV_64F).var()) >= 20.0
                )
                luma_ok = (0.06 <= luma <= 0.94) or (starlit_space and luma <= 0.94)
                a["clean"] = bool(a.get("clean", True)) and luma_ok and (flat_ratio < 0.86 or starlit_space)
                a["has_lip_flap"] = (a["shot_size"] == "CU") and bool(str(a.get("transcript", "")).strip())
                thumb_p = thumbs_dir / f"{a['atom_id']}.jpg"
                cv2.imwrite(str(thumb_p), cv2.resize(mid_frm, (320, 180), interpolation=cv2.INTER_CUBIC))
                a["thumb_path"] = str(thumb_p)
                a["filmstrip_path"] = save_three_frame_strip(frames_bgr, thumbs_dir / f"{a['atom_id']}_strip.jpg", peak_idx)
                sampled_pil_groups[idx] = [Image.fromarray(cv2.cvtColor(f, cv2.COLOR_BGR2RGB)) for f in frames_bgr]
            continue

        p = Path(uri)
        if not p.is_file():
            continue
        is_photo = atoms[idxs[0]].get("kind") == "photo"
        if is_photo:
            img = cv2.imread(str(p))
            for idx in idxs:
                a = atoms[idx]
                if img is None:
                    a["clean"] = False
                    continue
                h, w = img.shape[:2]
                a["width"], a["height"] = w, h
                a["luma"] = round(float(cv2.cvtColor(img, cv2.COLOR_BGR2GRAY).mean() / 255.0), 4)
                a["motion_energy"] = 0.0
                a["shot_size"] = estimate_shot_size(img, face_cascade, profile_cascade, hog_person)
                eye_pt, gz = _detect_subject_center_and_gaze(img, face_cascade, profile_cascade, hog_person)
                a["cam_vec"] = [0.0, 0.0, 0.0]
                a["eye_start"] = eye_pt
                a["eye_end"] = eye_pt
                a["gaze_dir"] = float(gz)
                a["action_curve"] = []
                a["phash"] = compute_phash(img)
                a["letterbox_ratio"] = 0.0
                a["has_corner_bug"] = False
                a["crop_zoom"] = 1.0
                flat_ratio = compute_flat_banner_ratio(img)
                a["flat_banner_ratio"] = round(flat_ratio, 4)
                a["clean"] = (0.05 <= a["luma"] <= 0.96) and (flat_ratio < 0.86)
                thumb_p = thumbs_dir / f"{a['atom_id']}.jpg"
                thumb = cv2.resize(img, (320, 180))
                cv2.imwrite(str(thumb_p), thumb)
                a["thumb_path"] = str(thumb_p)
                rgb = cv2.cvtColor(img, cv2.COLOR_BGR2RGB)
                sampled_pil_groups[idx] = [Image.fromarray(rgb)]
            continue

        cap = cv2.VideoCapture(str(p))
        if not cap.isOpened():
            for idx in idxs:
                atoms[idx]["clean"] = False
            continue
        total_frames = cap.get(cv2.CAP_PROP_FRAME_COUNT)
        fps = cap.get(cv2.CAP_PROP_FPS) or 24.0
        total_dur_ms = (total_frames / fps) * 1000.0 if total_frames > 0 else 1e9

        for idx in idxs:
            a = atoms[idx]
            s_ms, e_ms = int(a.get("start_ms", 0)), int(a.get("end_ms", 0))
            span = max(1, e_ms - s_ms)
            # 1.0 fps Tier-1 coverage on 5s atoms (5 frames: 10%, 30%, 50%, 70%, 90%)
            pts = [s_ms + int(span * f) for f in (0.10, 0.30, 0.50, 0.70, 0.90)]
            frames_bgr: list[np.ndarray] = []
            measured_offsets[idx] = []
            for t_ms in pts:
                if not cap.set(cv2.CAP_PROP_POS_MSEC, float(t_ms)):
                    continue
                ok, frm = cap.read()
                if ok and frm is not None:
                    actual = cap.get(cv2.CAP_PROP_POS_MSEC)
                    if np.isfinite(actual) and actual > 0 and not s_ms <= actual < e_ms:
                        continue
                    measured_offsets[idx].append(source_offset_ms(actual, t_ms, s_ms, e_ms, fps))
                    frames_bgr.append(frm)
            if not frames_bgr:
                a["clean"] = False
                continue

            grays = [cv2.resize(cv2.cvtColor(f, cv2.COLOR_BGR2GRAY), (160, 90)).astype(np.float32) / 255.0 for f in frames_bgr]
            luma = float(np.mean([g.mean() for g in grays]))
            if len(grays) >= 2:
                diffs = [float(np.abs(grays[k + 1] - grays[k]).mean()) for k in range(len(grays) - 1)]
                motion = float(np.mean(diffs))
                peak_idx = min(len(frames_bgr) - 1, 1 + int(np.argmax(diffs)))
            else:
                motion = 0.0
                peak_idx = len(frames_bgr) // 2
            peak_frame_rel_idx[idx] = peak_idx
            mid_frm = frames_bgr[peak_idx]
            h, w = mid_frm.shape[:2]
            a["width"], a["height"] = w, h

            a["luma"] = round(luma, 4)
            a["motion_energy"] = round(motion, 4)
            a["motion_direction"] = compute_optical_flow_direction(frames_bgr)
            micro = analyze_micro_editing_signals(frames_bgr, face_cascade, profile_cascade, hog_person)
            a["cam_vec"] = micro["cam_vec"]
            a["eye_start"] = micro["eye_start"]
            a["eye_end"] = micro["eye_end"]
            a["gaze_dir"] = micro["gaze_dir"]
            a["action_curve"] = micro["action_curve"]
            a["shot_size"] = estimate_shot_size(mid_frm, face_cascade, profile_cascade, hog_person)
            a["phash"] = compute_phash(mid_frm)
            safe = analyze_safe_crop(frames_bgr, face_cascade, focal_xy=micro.get("eye_start"))
            a["letterbox_ratio"] = safe["letterbox_ratio"]
            a["has_corner_bug"] = safe["has_corner_bug"]
            a["has_burned_subs"] = safe["has_burned_subs"]
            a["has_streamer_pip"] = safe["has_streamer_pip"]
            a["crop_zoom"] = safe["crop_zoom"]
            a["crop_offset_x"] = safe["crop_offset_x"]
            a["crop_offset_y"] = safe["crop_offset_y"]
            a["overlay_cropped_out"] = safe["overlay_cropped_out"]
            if a.get("has_lip_flap"):
                # Preserve the spoken soundtrack regardless of visible face detection.
                a["has_lip_flap"] = speech_face_risk(frames_bgr, face_cascade, profile_cascade)
                if not a["has_lip_flap"]:
                    a.setdefault("audio_tags", []).append("speech_without_detected_face")
            flat_ratio = compute_flat_banner_ratio(mid_frm)
            a["flat_banner_ratio"] = round(flat_ratio, 4)
            starlit_space = luma >= 0.025 and (
                int(mid_frm.max()) >= 140
                or float(cv2.Laplacian(cv2.cvtColor(mid_frm, cv2.COLOR_BGR2GRAY), cv2.CV_64F).var()) >= 20.0
            )
            luma_ok = (0.06 <= luma <= 0.94) or (starlit_space and luma <= 0.94)
            a["clean"] = luma_ok and (flat_ratio < 0.86 or starlit_space)

            thumb_p = thumbs_dir / f"{a['atom_id']}.jpg"
            cv2.imwrite(str(thumb_p), cv2.resize(mid_frm, (320, 180)))
            a["thumb_path"] = str(thumb_p)
            a["filmstrip_path"] = save_three_frame_strip(frames_bgr, thumbs_dir / f"{a['atom_id']}_strip.jpg", peak_idx)

            group = [Image.fromarray(cv2.cvtColor(f, cv2.COLOR_BGR2RGB)) for f in frames_bgr]
            # Keep physical measurements on the original grid. Only densify local
            # semantic observations, preserving the original motion peak by identity.
            offsets = measured_offsets[idx]
            extras = reaction_offsets(offsets, a["shot_size"]) if a["clean"] else []
            if extras and all(t is not None for t in offsets) and offsets == sorted(set(offsets)):
                peak_time = offsets[peak_idx]
                by_time = dict(zip(offsets, group))
                for rel in extras:
                    if not cap.set(cv2.CAP_PROP_POS_MSEC, float(s_ms + rel)):
                        continue
                    ok, frame = cap.read()
                    if not ok or frame is None:
                        continue
                    t = source_offset_ms(cap.get(cv2.CAP_PROP_POS_MSEC), s_ms + rel, s_ms, e_ms, fps)
                    if t is not None and t not in by_time:
                        probe = Image.fromarray(cv2.cvtColor(frame, cv2.COLOR_BGR2RGB))
                        probe.thumbnail((768, 768))
                        by_time[t] = probe
                measured_offsets[idx] = sorted(by_time)
                peak_frame_rel_idx[idx] = measured_offsets[idx].index(peak_time)
                group = [by_time[t] for t in measured_offsets[idx]]
            sampled_pil_groups[idx] = group
        cap.release()

        # In-RAM acoustic event tagging per shot window
        windows_ms = [(int(atoms[idx].get("start_ms", 0)), int(atoms[idx].get("end_ms", 0))) for idx in idxs]
        pcm_cached = source_audio_rms.get(uri)
        a_tags_list, spans = timed_audio_evidence(str(p), windows_ms, pcm_16k=pcm_cached)
        for idx, atags, measured in zip(idxs, a_tags_list, spans):
            atoms[idx]["audio_spans"] = measured
            if "speech_without_detected_face" in atoms[idx].get("audio_tags", []):
                atags = ["speech_without_detected_face", *atags]
            if (atoms[idx].get("has_lip_flap") or "speech_without_detected_face" in atags) and "dialogue_active" not in atags:
                atags = ["dialogue_active"] + atags
            atoms[idx]["audio_tags"] = atags[:4]

    # Stage 3: keep both a search vector and time-local evidence from the same inference.
    processor = AutoProcessor.from_pretrained(model_id, local_files_only=True)
    dtype = torch.float16 if device == "cuda" else torch.float32
    model = AutoModel.from_pretrained(model_id, local_files_only=True, torch_dtype=dtype).to(device).eval()

    flat_imgs: list[Image.Image] = []
    group_slices: list[tuple[int, int, int]] = []
    for idx, grp in enumerate(sampled_pil_groups):
        if not grp or not atoms[idx].get("clean", True):
            continue
        start_i = len(flat_imgs)
        flat_imgs.extend(grp)
        group_slices.append((idx, start_i, len(flat_imgs)))

    all_feats: list[torch.Tensor] = []
    batch_sz = 24
    with torch.no_grad():
        for i in range(0, len(flat_imgs), batch_sz):
            batch = flat_imgs[i:i + batch_sz]
            inputs = processor(images=batch, return_tensors="pt").to(device)
            feats = model.get_image_features(**inputs)
            if hasattr(feats, "pooler_output"):
                feats = feats.pooler_output
            feats = F.normalize(feats.float(), p=2, dim=-1).cpu()
            all_feats.append(feats)

    if all_feats:
        mat = torch.cat(all_feats, dim=0)
        # Stage 3.5: Zero-cost GPU SigLIP2 Logo / Gameplay / Text-Slide Visual Gate
        bad_prompts = [
            "a website logo banner, brand trademark screen, or red or purple news logo graphic like toi or yahoo",
            "a video game screenshot, 3d nintendo cartoon gameplay, or animated game ui",
            "a solid black empty screen or plain white graphic text card",
        ]
        good_prompts = [
            "a real photograph or documentary video frame captured in the real world",
            "a cinematic scene of animals, nature, helicopters, mountains, storms, airplanes, or space",
        ]
        bi = processor(text=bad_prompts, padding="max_length", max_length=64, truncation=True, return_tensors="pt").to(device)
        gi = processor(text=good_prompts, padding="max_length", max_length=64, truncation=True, return_tensors="pt").to(device)
        with torch.no_grad():
            bf = model.get_text_features(**bi)
            gf = model.get_text_features(**gi)
            if hasattr(bf, "pooler_output"):
                bf = bf.pooler_output
            if hasattr(gf, "pooler_output"):
                gf = gf.pooler_output
            bf = F.normalize(bf.float(), p=2, dim=-1).cpu()
            gf = F.normalize(gf.float(), p=2, dim=-1).cpu()

        gated_cnt = 0
        phys_by_idx: dict[int, dict] = {}
        card_indices: list[int] = []
        card_embs: list[torch.Tensor] = []

        for idx, s_i, e_i in group_slices:
            n_g = e_i - s_i
            if n_g >= 3:
                mean_v = mat[s_i:e_i].mean(dim=0)
                peak_rel = min(peak_frame_rel_idx.get(idx, n_g // 2), n_g - 1)
                peak_v = mat[s_i + peak_rel]
                pooled = F.normalize((0.75 * mean_v + 0.25 * peak_v).unsqueeze(0), p=2, dim=-1).squeeze(0)
            else:
                pooled = F.normalize(mat[s_i:e_i].mean(dim=0, keepdim=True), p=2, dim=-1).squeeze(0)
            atoms[idx]["embedding"] = [round(float(x), 6) for x in pooled.tolist()]
            if idx in measured_offsets:
                samples = pack_samples(measured_offsets[idx], mat[s_i:e_i].tolist())
                if samples:
                    atoms[idx]["visual_samples"] = samples
            bad_sim = float((pooled @ bf.T).max())
            good_sim = float((pooled @ gf.T).max())
            diff = bad_sim - good_sim
            flat_r = float(atoms[idx].get("flat_banner_ratio", 0.0))
            if diff > 0.022 or (diff > 0.005 and flat_r >= 0.62):
                atoms[idx]["clean"] = False
                tags = list(atoms[idx].get("tags") or [])
                if "siglip_trash_gate" not in tags:
                    tags.append("siglip_trash_gate")
                atoms[idx]["tags"] = tags
                gated_cnt += 1
                continue

            pil_mid = sampled_pil_groups[idx][len(sampled_pil_groups[idx]) // 2]
            mid_bgr = cv2.cvtColor(np.array(pil_mid), cv2.COLOR_RGB2BGR)
            phys_by_idx[idx] = compute_visual_cinematography(
                [mid_bgr],
                atoms[idx].get("kind") == "photo",
                float(atoms[idx].get("motion_energy", 0.0) or 0.0),
                float(atoms[idx].get("letterbox_ratio", 0.0) or 0.0),
                bool(atoms[idx].get("has_corner_bug", False)),
                flat_r,
            )
            mdir = str(atoms[idx].get("motion_direction", "") or "")
            if mdir and mdir != "static_locked" and atoms[idx].get("kind") != "photo":
                phys_by_idx[idx]["camera_movement"] = mdir
            card_indices.append(idx)
            card_embs.append(pooled)

        if gated_cnt:
            print(f"SigLIP2 Visual Trash Gate filtered {gated_cnt} banner/game/blank atom(s).", flush=True)

        if card_embs:
            emb_stack = torch.stack(card_embs, dim=0)
            apply_semantic_topic_gate(model, processor, device, emb_stack, atoms, card_indices, topic)
            stamped = run_5d_scene_card_probes(model, processor, device, emb_stack, atoms, card_indices, phys_by_idx)
            print(f"SigLIP2 5D Auto-SceneCard profiled {stamped} clean atom(s).", flush=True)

    del model
    gc.collect()
    if device == "cuda":
        torch.cuda.empty_cache()

    out_path.write_text(json.dumps(atoms), encoding="utf-8")


def enrich_cards_mode(atoms_path: Path, out_path: Path, model_id: str, topic: str = "") -> None:
    """Fast GPU+OpenCV 5D SceneCard profiler for existing Vault atoms that already have embeddings."""
    atoms: list[dict] = json.loads(atoms_path.read_text(encoding="utf-8"))
    target_indices: list[int] = []
    phys_by_idx: dict[int, dict] = {}
    emb_list: list[list[float]] = []

    for idx, a in enumerate(atoms):
        if not a.get("clean", True):
            continue
        emb = a.get("embedding") or []
        if not emb:
            continue
        existing = a.get("scene_card")
        if isinstance(existing, dict) and existing.get("vlm_verified_clean") and not existing.get("auto_inferred", True):
            continue

        img = None
        for cand_p in (a.get("thumb_path", ""), a.get("uri", "")):
            if cand_p and not str(cand_p).startswith("sprite:") and Path(cand_p).is_file():
                img = cv2.imread(str(cand_p))
                if img is not None:
                    break
        frames = [img] if img is not None else []
        phys_by_idx[idx] = compute_visual_cinematography(
            frames,
            a.get("kind") == "photo",
            float(a.get("motion_energy", 0.0) or 0.0),
            float(a.get("letterbox_ratio", 0.0) or 0.0),
            bool(a.get("has_corner_bug", False)),
            float(a.get("flat_banner_ratio", 0.0) or 0.0),
        )
        target_indices.append(idx)
        emb_list.append(emb)

    if target_indices:
        device = "cuda" if torch.cuda.is_available() else "cpu"
        processor = AutoProcessor.from_pretrained(model_id, local_files_only=True)
        dtype = torch.float16 if device == "cuda" else torch.float32
        model = AutoModel.from_pretrained(model_id, local_files_only=True, torch_dtype=dtype).to(device).eval()
        emb_mat = F.normalize(torch.tensor(emb_list, dtype=torch.float32), p=2, dim=-1)
        apply_semantic_topic_gate(model, processor, device, emb_mat, atoms, target_indices, topic)
        stamped = run_5d_scene_card_probes(model, processor, device, emb_mat, atoms, target_indices, phys_by_idx)
        print(f"5D enrich-cards profiled {stamped}/{len(atoms)} atom(s) on {device}.", flush=True)
        del model
        gc.collect()
        if device == "cuda":
            torch.cuda.empty_cache()

    out_path.write_text(json.dumps(atoms), encoding="utf-8")


def probe_ram_mode(input_arg: str, output_arg: str, model_id: str, cli_topic: str = "", cli_cue: str = "") -> None:
    """Zero-SSD In-RAM probe & filter: decode base64 RGB384 frames from stdin, run OpenCV physics + SigLIP2 on GPU."""
    raw_in = sys.stdin.read() if input_arg == "-" else Path(input_arg).read_text(encoding="utf-8")
    payload = json.loads(raw_in) if raw_in.strip() else {}
    topic = (payload.get("topic") or cli_topic or "").strip()
    cue = (payload.get("cue") or cli_cue or "").strip()
    items = payload.get("items") or []

    if not items:
        out_json = "[]"
        if output_arg == "-":
            sys.stdout.write(out_json)
            sys.stdout.flush()
        else:
            Path(output_arg).write_text(out_json, encoding="utf-8")
        return

    device = "cuda" if torch.cuda.is_available() else "cpu"
    processor = AutoProcessor.from_pretrained(model_id, local_files_only=True)
    dtype = torch.float16 if device == "cuda" else torch.float32
    model = AutoModel.from_pretrained(model_id, local_files_only=True, torch_dtype=dtype).to(device).eval()

    bad_prompts = [
        "a website logo banner, brand trademark screen, or red or purple news logo graphic",
        "a solid black empty screen, error screen, or plain white graphic text card",
    ]
    good_prompts = [
        "a real photograph, documentary footage, movie scene, or gameplay frame",
        "a clear cinematic scene with visible subjects, environment, or action",
    ]

    def _encode_txt(txts: list[str], encoder) -> torch.Tensor:
        if not txts:
            return torch.zeros((0, 1152), dtype=torch.float32)
        inp = processor(text=[t.lower() for t in txts], padding="max_length", max_length=64, truncation=True, return_tensors="pt").to(device)
        with torch.no_grad():
            feats = encoder.get_text_features(**inp)
            if hasattr(feats, "pooler_output"):
                feats = feats.pooler_output
            return F.normalize(feats.float(), p=2, dim=-1).cpu()

    bf = _encode_txt(bad_prompts, model)
    gf = _encode_txt(good_prompts, model)
    tf = _encode_txt([topic, f"a photo of {topic}"], model) if topic else None
    cf = _encode_txt([cue, f"a photo of {cue}"], model) if cue else None

    all_pil: list[Image.Image] = []
    item_slices: list[tuple[int, int, int, list[np.ndarray]]] = []
    for idx, it in enumerate(items):
        b64_list = it.get("frames_rgb384_b64") or []
        bgr_list: list[np.ndarray] = []
        s_i = len(all_pil)
        for b64 in b64_list:
            raw = base64.b64decode(b64)
            if len(raw) < 384 * 384 * 3:
                continue
            rgb = np.frombuffer(raw[: 384 * 384 * 3], dtype=np.uint8).reshape((384, 384, 3))
            all_pil.append(Image.fromarray(rgb))
            bgr_list.append(cv2.cvtColor(rgb, cv2.COLOR_RGB2BGR))
        item_slices.append((idx, s_i, len(all_pil), bgr_list))

    img_feats_list: list[torch.Tensor] = []
    with torch.no_grad():
        for i in range(0, len(all_pil), 16):
            batch = all_pil[i : i + 16]
            inp = processor(images=batch, return_tensors="pt").to(device)
            feats = model.get_image_features(**inp)
            if hasattr(feats, "pooler_output"):
                feats = feats.pooler_output
            img_feats_list.append(F.normalize(feats.float(), p=2, dim=-1).cpu())
    img_mat = torch.cat(img_feats_list, dim=0) if img_feats_list else torch.zeros((0, 1152), dtype=torch.float32)

    verdicts: list[dict] = []
    for idx, s_i, e_i, bgr_list in item_slices:
        it = items[idx]
        url = str(it.get("url", ""))
        res_pen = float(it.get("resolution_penalty", 0.0) or 0.0)
        if e_i <= s_i or not bgr_list:
            verdicts.append({
                "url": url, "pass": False, "reject_reason": "no_decoded_frames",
                "topic_sim": 0.0, "cue_sim": 0.0, "trash_diff": 0.0,
                "luma": 0.0, "blur_var": 0.0, "has_corner_bug": False,
                "resolution_penalty": res_pen, "combined_score": -99.0, "embedding": [],
            })
            continue

        mid_bgr = bgr_list[len(bgr_list) // 2]
        gray = cv2.cvtColor(mid_bgr, cv2.COLOR_BGR2GRAY)
        luma = float(np.mean([cv2.cvtColor(f, cv2.COLOR_BGR2GRAY).mean() / 255.0 for f in bgr_list]))
        blur_var = float(cv2.Laplacian(gray, cv2.CV_64F).var())
        flat_r = compute_flat_banner_ratio(mid_bgr)
        _, has_bug, _ = detect_letterbox_and_corner_bug(bgr_list)

        pooled = F.normalize(img_mat[s_i:e_i].mean(dim=0, keepdim=True), p=2, dim=-1).squeeze(0)
        bad_sim = float((pooled @ bf.T).max())
        good_sim = float((pooled @ gf.T).max())
        trash_diff = bad_sim - good_sim
        topic_sim = float((pooled @ tf.T).max()) if tf is not None else 0.0
        cue_sim = float((pooled @ cf.T).max()) if cf is not None else topic_sim

        reject_reason = ""
        if luma < 0.05 or luma > 0.96:
            reject_reason = f"extreme_luma({luma:.2f})"
        elif flat_r >= 0.86:
            reject_reason = f"flat_banner({flat_r:.2f})"
        elif blur_var < 8.0:
            reject_reason = f"too_blurry({blur_var:.1f})"
        elif trash_diff > 0.025:
            reject_reason = f"trash_gate({trash_diff:.3f})"
        elif topic and topic_sim < 0.055 and cue_sim < 0.065:
            reject_reason = f"off_topic(topic={topic_sim:.3f},cue={cue_sim:.3f})"

        passed = (reject_reason == "")
        combined = (0.60 * cue_sim + 0.40 * topic_sim) * 30.0 - max(0.0, trash_diff) * 20.0 + res_pen
        verdicts.append({
            "url": url,
            "pass": passed,
            "reject_reason": reject_reason,
            "topic_sim": round(topic_sim, 4),
            "cue_sim": round(cue_sim, 4),
            "trash_diff": round(trash_diff, 4),
            "luma": round(luma, 4),
            "blur_var": round(blur_var, 2),
            "has_corner_bug": bool(has_bug),
            "resolution_penalty": round(res_pen, 3),
            "combined_score": round(combined, 3),
            "embedding": [round(float(x), 6) for x in pooled.tolist()],
        })

    del model
    gc.collect()
    if device == "cuda":
        torch.cuda.empty_cache()

    out_json = json.dumps(verdicts)
    if output_arg == "-":
        sys.stdout.write(out_json)
        sys.stdout.flush()
    else:
        Path(output_arg).write_text(out_json, encoding="utf-8")


def _sample_6frame_strip_b64(uri: str, start_ms: int, end_ms: int) -> str | None:
    """Sample 6 evenly-spaced frames from a video atom into a compact in-RAM JPEG strip (no disk writes)."""
    p = Path(uri)
    if not p.is_file():
        return None
    cap = cv2.VideoCapture(str(p))
    if not cap.isOpened():
        return None
    span = max(300, end_ms - start_ms)
    tiles: list[np.ndarray] = []
    for f in (0.08, 0.24, 0.42, 0.58, 0.76, 0.92):
        cap.set(cv2.CAP_PROP_POS_MSEC, float(start_ms + int(span * f)))
        ok, frm = cap.read()
        if ok and frm is not None:
            tiles.append(cv2.resize(frm, (256, 144), interpolation=cv2.INTER_AREA))
    cap.release()
    if not tiles:
        return None
    strip = np.hstack(tiles)
    ok, buf = cv2.imencode(".jpg", strip, [int(cv2.IMWRITE_JPEG_QUALITY), 80])
    if not ok:
        return None
    return base64.b64encode(buf.tobytes()).decode("ascii")


def _call_vision_vlm_json(backend: str, vlm_model: str, img_b64: str) -> dict | None:
    vlm_model = remote_model(backend, vlm_model)
    prompt = (
        "Analyze this 6-frame chronological filmstrip from left to right. "
        "Return strict JSON only with keys: "
        '{"literal_action": "concise subject + directional action + setting", '
        '"emotion": "one emotion tag", "ocr_text": "exact visible on-screen text/HUD/titles or empty string"}.'
    )
    try:
        if backend == "gemini":
            key = os.environ.get("GEMINI_API_KEY", "").strip()
            if not key:
                return None
            mdl = vlm_model
            url = f"https://generativelanguage.googleapis.com/v1beta/models/{mdl}:generateContent?key={key}"
            body = json.dumps({
                "contents": [{
                    "parts": [
                        {"text": prompt},
                        {"inline_data": {"mime_type": "image/jpeg", "data": img_b64}},
                    ]
                }],
                "generationConfig": {"response_mime_type": "application/json"},
            }).encode("utf-8")
            req = urllib.request.Request(url, data=body, headers={"Content-Type": "application/json"})
            with urllib.request.urlopen(req, timeout=25) as resp:
                data = json.loads(resp.read().decode("utf-8"))
            txt = data["candidates"][0]["content"]["parts"][0]["text"]
            return json.loads(txt)
        if backend == "openai":
            key = os.environ.get("OPENAI_API_KEY", "").strip()
            if not key:
                return None
            mdl = vlm_model
            body = json.dumps({
                "model": mdl,
                "response_format": {"type": "json_object"},
                "messages": [{
                    "role": "user",
                    "content": [
                        {"type": "text", "text": prompt},
                        {"type": "image_url", "image_url": {"url": f"data:image/jpeg;base64,{img_b64}"}},
                    ],
                }],
                "max_tokens": 220,
            }).encode("utf-8")
            req = urllib.request.Request(
                "https://api.openai.com/v1/chat/completions",
                data=body,
                headers={"Content-Type": "application/json", "Authorization": f"Bearer {key}"},
            )
            with urllib.request.urlopen(req, timeout=25) as resp:
                data = json.loads(resp.read().decode("utf-8"))
            txt = data["choices"][0]["message"]["content"]
            return json.loads(txt)
    except Exception as exc:
        print(f"VLM enrich warning ({backend}): {exc}", file=sys.stderr, flush=True)
    return None


def enrich_deep_mode(
    in_path: Path,
    out_path: Path,
    vlm_backend: str = "auto",
    vlm_model: str = "",
    max_atoms: int = 0,
) -> None:
    """Enrich clean atoms with in-RAM acoustic tags, optical flow direction, and optional 6-frame VLM OCR/action."""
    raw_obj = json.loads(in_path.read_text(encoding="utf-8-sig"))
    is_vault_store = isinstance(raw_obj, dict) and "atoms" in raw_obj
    atoms: list[dict] = raw_obj["atoms"] if is_vault_store else raw_obj

    backend = (vlm_backend or "auto").strip().lower()
    if backend == "auto":
        backend = "none"  # An inherited API key never authorizes an upload.
    vlm_model = remote_model(backend, vlm_model)

    # 1. Batch in-RAM acoustic tagging per unique video source
    by_uri: dict[str, list[int]] = defaultdict(list)
    for idx, a in enumerate(atoms):
        if a.get("clean", True) and a.get("kind") == "video" and a.get("uri") and Path(a["uri"]).is_file():
            if not a.get("audio_spans") and not a.get("audio_tags"):
                by_uri[a["uri"]].append(idx)

    audio_tagged = 0
    for uri, idxs in by_uri.items():
        windows = [(int(atoms[i].get("start_ms", 0)), int(atoms[i].get("end_ms", 0))) for i in idxs]
        tags_list, spans = timed_audio_evidence(uri, windows)
        for i, atags, measured in zip(idxs, tags_list, spans):
            atoms[i]["audio_spans"] = measured
            if "speech_without_detected_face" in atoms[i].get("audio_tags", []):
                atags = ["speech_without_detected_face", *atags]
            if (atoms[i].get("has_lip_flap") or "speech_without_detected_face" in atags) and "dialogue_active" not in atags:
                atags = ["dialogue_active"] + atags
            atoms[i]["audio_tags"] = atags[:4]
            audio_tagged += 1

    # 2. Optical flow direction + optional VLM enrichment
    flow_tagged = 0
    vlm_enriched = 0
    vlm_budget = max_atoms if max_atoms > 0 else len(atoms)

    if backend == "local":
        gc.collect()
        if torch.cuda.is_available():
            torch.cuda.empty_cache()
        if importlib.util.find_spec("qwen_vl_utils") is None:
            print("VLM local requested but qwen_vl_utils/Qwen-VL not installed; continuing with flow + audio enrichment.", file=sys.stderr, flush=True)
            backend = "none"

    for a in atoms:
        if not a.get("clean", True):
            continue
        uri = str(a.get("uri", ""))
        if a.get("kind") == "video" and uri and Path(uri).is_file() and not a.get("motion_direction"):
            cap = cv2.VideoCapture(uri)
            if cap.isOpened():
                s_ms, e_ms = int(a.get("start_ms", 0)), int(a.get("end_ms", 0))
                span = max(300, e_ms - s_ms)
                frms: list[np.ndarray] = []
                for f in (0.15, 0.50, 0.85):
                    cap.set(cv2.CAP_PROP_POS_MSEC, float(s_ms + int(span * f)))
                    ok, frm = cap.read()
                    if ok and frm is not None:
                        frms.append(frm)
                cap.release()
                if frms:
                    mdir = compute_optical_flow_direction(frms)
                    a["motion_direction"] = mdir
                    if isinstance(a.get("scene_card"), dict) and mdir != "static_locked":
                        a["scene_card"]["camera_movement"] = mdir
                    flow_tagged += 1

        if backend in ("gemini", "openai") and vlm_enriched < vlm_budget:
            if a.get("kind") == "video" and uri and Path(uri).is_file():
                b64 = _sample_6frame_strip_b64(uri, int(a.get("start_ms", 0)), int(a.get("end_ms", 0)))
            elif uri and Path(uri).is_file():
                img = cv2.imread(uri)
                if img is not None:
                    ok, buf = cv2.imencode(".jpg", cv2.resize(img, (512, 288)), [int(cv2.IMWRITE_JPEG_QUALITY), 82])
                    b64 = base64.b64encode(buf.tobytes()).decode("ascii") if ok else None
                else:
                    b64 = None
            else:
                b64 = None

            if b64:
                res = _call_vision_vlm_json(backend, vlm_model, b64)
                if isinstance(res, dict):
                    act = str(res.get("literal_action", "") or "").strip()
                    emo = str(res.get("emotion", "") or "").strip()
                    ocr = str(res.get("ocr_text", "") or "").strip()
                    if act:
                        a["action_caption"] = act
                    if ocr:
                        a["ocr_text"] = ocr
                    card = a.get("scene_card")
                    if not isinstance(card, dict):
                        card = {}
                    if act:
                        card["literal_action"] = act
                    if emo:
                        vibes = list(card.get("vibes") or [])
                        if emo not in vibes:
                            vibes.insert(0, emo)
                        card["vibes"] = vibes[:3]
                    # A strip caption is a hypothesis, not verification of a specific trim.
                    card["vlm_verified_clean"] = False
                    card["auto_inferred"] = True
                    a["scene_card"] = card
                    vlm_enriched += 1

    if is_vault_store:
        raw_obj["atoms"] = atoms
        out_path.write_text(json.dumps(raw_obj, ensure_ascii=False, indent=2), encoding="utf-8")
    else:
        out_path.write_text(json.dumps(atoms, ensure_ascii=False, indent=2), encoding="utf-8")
    print(f"DeepEnrich ({backend}): audio_tagged={audio_tagged}, flow_tagged={flow_tagged}, vlm_enriched={vlm_enriched}", flush=True)
