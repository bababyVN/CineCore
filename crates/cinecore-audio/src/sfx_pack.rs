use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::f64::consts::PI;
use std::fs;
use std::path::{Path, PathBuf};

const SAMPLE_RATE: u32 = 44_100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SfxKind {
    WhooshFast,
    WhooshDeep,
    RiserTension,
    SubBoom,
    CameraShutter,
    PaperSlide,
    PopTick,
    AmbienceCinemaBed,
    ComedyPop,
    RecordScratch,
    CuriosityDing,
}

impl SfxKind {
    pub const ALL: [SfxKind; 11] = [
        SfxKind::WhooshFast,
        SfxKind::WhooshDeep,
        SfxKind::RiserTension,
        SfxKind::SubBoom,
        SfxKind::CameraShutter,
        SfxKind::PaperSlide,
        SfxKind::PopTick,
        SfxKind::AmbienceCinemaBed,
        SfxKind::ComedyPop,
        SfxKind::RecordScratch,
        SfxKind::CuriosityDing,
    ];

    pub fn file_stem(self) -> &'static str {
        match self {
            SfxKind::WhooshFast => "whoosh_fast",
            SfxKind::WhooshDeep => "whoosh_deep",
            SfxKind::RiserTension => "riser_tension",
            SfxKind::SubBoom => "sub_boom",
            SfxKind::CameraShutter => "camera_shutter",
            SfxKind::PaperSlide => "paper_slide",
            SfxKind::PopTick => "pop_tick",
            SfxKind::AmbienceCinemaBed => "ambience_cinema_bed",
            SfxKind::ComedyPop => "comedy_pop",
            SfxKind::RecordScratch => "record_scratch",
            SfxKind::CuriosityDing => "curiosity_ding",
        }
    }

    pub fn default_duration_ms(self) -> u64 {
        match self {
            SfxKind::WhooshFast => 380,
            SfxKind::WhooshDeep => 650,
            SfxKind::RiserTension => 1600,
            SfxKind::SubBoom => 1350,
            SfxKind::CameraShutter => 220,
            SfxKind::PaperSlide => 340,
            SfxKind::PopTick => 120,
            SfxKind::AmbienceCinemaBed => 12_000,
            SfxKind::ComedyPop => 160,
            SfxKind::RecordScratch => 320,
            SfxKind::CuriosityDing => 480,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SfxPack {
    pub files: HashMap<SfxKind, PathBuf>,
    pub gains: HashMap<SfxKind, f64>,
}

impl SfxPack {
    pub fn path_for(&self, kind: SfxKind) -> Option<&Path> {
        self.files.get(&kind).map(|p| p.as_path())
    }
}

struct XorShift64(u64);

impl XorShift64 {
    fn next_bipolar(&mut self) -> f64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        ((x as f64 / u64::MAX as f64) * 2.0) - 1.0
    }
}

fn write_wav_mono_i16(out: &Path, sample_rate: u32, samples: &[f64]) -> Result<()> {
    if let Some(p) = out.parent() {
        fs::create_dir_all(p)?;
    }
    let mut pcm = Vec::with_capacity(samples.len() * 2);
    for &s in samples {
        let clamped = s.clamp(-0.98, 0.98);
        let q = (clamped * i16::MAX as f64) as i16;
        pcm.extend_from_slice(&q.to_le_bytes());
    }
    let data_len = pcm.len() as u32;
    let byte_rate = sample_rate * 2;
    let mut buf = Vec::with_capacity(44 + pcm.len());
    buf.extend_from_slice(b"RIFF");
    buf.extend_from_slice(&(36 + data_len).to_le_bytes());
    buf.extend_from_slice(b"WAVEfmt ");
    buf.extend_from_slice(&16u32.to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes());
    buf.extend_from_slice(&sample_rate.to_le_bytes());
    buf.extend_from_slice(&byte_rate.to_le_bytes());
    buf.extend_from_slice(&2u16.to_le_bytes());
    buf.extend_from_slice(&16u16.to_le_bytes());
    buf.extend_from_slice(b"data");
    buf.extend_from_slice(&data_len.to_le_bytes());
    buf.extend_from_slice(&pcm);
    fs::write(out, buf)?;
    Ok(())
}

fn synth_whoosh(duration_s: f64, center_sweep_max: f64, sub_mix: f64, seed: u64) -> Vec<f64> {
    let n = (duration_s * SAMPLE_RATE as f64) as usize;
    let mut rng = XorShift64(seed);
    let mut lp1 = 0.0f64;
    let mut lp2 = 0.0f64;
    let mut hp_prev_in = 0.0f64;
    let mut hp_prev_out = 0.0f64;
    let mut out = Vec::with_capacity(n);

    for i in 0..n {
        let t = i as f64 / (n.saturating_sub(1).max(1)) as f64;
        let sec = i as f64 / SAMPLE_RATE as f64;
        let env = (PI * t).sin().powf(1.55) * (1.15 - 0.35 * t);
        let cutoff = 0.025 + center_sweep_max * (PI * t).sin().powf(1.2);
        let w = rng.next_bipolar();
        lp1 += cutoff * (w - lp1);
        lp2 += cutoff * (lp1 - lp2);
        let hp = 0.96 * (hp_prev_out + lp2 - hp_prev_in);
        hp_prev_in = lp2;
        hp_prev_out = hp;
        let sub = (2.0 * PI * (62.0 - 24.0 * t) * sec).sin() * sub_mix * (1.0 - t).powf(0.8);
        out.push((hp * 1.45 + sub) * env);
    }
    out
}

fn synth_riser_tension(duration_s: f64) -> Vec<f64> {
    let n = (duration_s * SAMPLE_RATE as f64) as usize;
    let mut rng = XorShift64(0xA15E_4001);
    let mut phase = 0.0f64;
    let mut lp = 0.0f64;
    let mut out = Vec::with_capacity(n);

    for i in 0..n {
        let t = i as f64 / (n.saturating_sub(1).max(1)) as f64;
        let freq = 110.0 * (920.0 / 110.0_f64).powf(t);
        phase += 2.0 * PI * freq / SAMPLE_RATE as f64;
        let tone = 0.6 * phase.sin() + 0.25 * (phase * 1.5).sin();
        let air_cutoff = 0.015 + 0.22 * t * t;
        let noise = rng.next_bipolar();
        lp += air_cutoff * (noise - lp);

        // Smooth ramp up with crisp cutoff at the final 1.5% so impact lands clean on cut
        let edge_fade = if t > 0.985 { (1.0 - t) / 0.015 } else { 1.0 };
        let env = t.powf(1.75) * edge_fade;
        out.push((tone * 0.55 + lp * 0.95) * env);
    }
    out
}

fn synth_sub_boom(duration_s: f64) -> Vec<f64> {
    let n = (duration_s * SAMPLE_RATE as f64) as usize;
    let mut rng = XorShift64(0xB00B_9901);
    let mut phase = 0.0f64;
    let mut out = Vec::with_capacity(n);

    for i in 0..n {
        let t = i as f64 / (n.saturating_sub(1).max(1)) as f64;
        let sec = i as f64 / SAMPLE_RATE as f64;
        let attack = (sec / 0.008).min(1.0);
        let freq = 34.0 + 62.0 * (-sec * 11.0).exp();
        phase += 2.0 * PI * freq / SAMPLE_RATE as f64;
        let sub = phase.sin() * (-sec * 3.1).exp();
        let transient_click = if sec < 0.04 {
            rng.next_bipolar() * (-sec * 95.0).exp() * 0.35
        } else {
            0.0
        };
        let tail_fade = if t > 0.92 { (1.0 - t) / 0.08 } else { 1.0 };
        out.push((sub * 0.85 + transient_click) * attack * tail_fade);
    }
    out
}

fn synth_camera_shutter(duration_s: f64) -> Vec<f64> {
    let n = (duration_s * SAMPLE_RATE as f64) as usize;
    let mut rng = XorShift64(0xC4FE_7702);
    let mut prev_in = 0.0f64;
    let mut prev_out = 0.0f64;
    let mut out = Vec::with_capacity(n);

    for i in 0..n {
        let sec = i as f64 / SAMPLE_RATE as f64;
        let burst1 = (-((sec - 0.004) / 0.009).powi(2)).exp();
        let burst2 = 0.80 * (-((sec - 0.068) / 0.011).powi(2)).exp();
        let mech = (2.0 * PI * 2400.0 * sec).sin() * 0.25 + rng.next_bipolar() * 0.85;
        let hp = 0.88 * (prev_out + mech - prev_in);
        prev_in = mech;
        prev_out = hp;
        out.push(hp * (burst1 + burst2) * 0.82);
    }
    out
}

fn synth_paper_slide(duration_s: f64) -> Vec<f64> {
    let n = (duration_s * SAMPLE_RATE as f64) as usize;
    let mut rng = XorShift64(0x9A9E_4403);
    let mut lp = 0.0f64;
    let mut prev_in = 0.0f64;
    let mut prev_out = 0.0f64;
    let mut out = Vec::with_capacity(n);

    for i in 0..n {
        let t = i as f64 / (n.saturating_sub(1).max(1)) as f64;
        let env = (PI * t).sin().powf(1.2) * (0.7 + 0.3 * (2.0 * PI * 7.0 * t).sin().abs());
        let w = rng.next_bipolar();
        lp += 0.16 * (w - lp);
        let bp = 0.92 * (prev_out + lp - prev_in);
        prev_in = lp;
        prev_out = bp;
        out.push(bp * env * 0.85);
    }
    out
}

fn synth_pop_tick(duration_s: f64) -> Vec<f64> {
    let n = (duration_s * SAMPLE_RATE as f64) as usize;
    let mut phase = 0.0f64;
    let mut out = Vec::with_capacity(n);

    for i in 0..n {
        let sec = i as f64 / SAMPLE_RATE as f64;
        let t = i as f64 / (n.saturating_sub(1).max(1)) as f64;
        let freq = 520.0 + 360.0 * (1.0 - (-sec * 40.0).exp());
        phase += 2.0 * PI * freq / SAMPLE_RATE as f64;
        let attack = (sec / 0.003).min(1.0);
        let env = (-sec * 34.0).exp() * attack * if t > 0.9 { (1.0 - t) / 0.1 } else { 1.0 };
        out.push(phase.sin() * env * 0.72);
    }
    out
}

fn synth_ambience_cinema_bed(duration_s: f64) -> Vec<f64> {
    let n = (duration_s * SAMPLE_RATE as f64) as usize;
    let mut rng = XorShift64(0xBE00_8804);
    let mut lp1 = 0.0f64;
    let mut lp2 = 0.0f64;
    let mut raw = Vec::with_capacity(n);

    for i in 0..n {
        let sec = i as f64 / SAMPLE_RATE as f64;
        let w = rng.next_bipolar();
        lp1 += 0.0045 * (w - lp1);
        lp2 += 0.0035 * (lp1 - lp2);
        let sub_hum = 0.03 * (2.0 * PI * 48.0 * sec).sin() + 0.018 * (2.0 * PI * 72.0 * sec).sin();
        raw.push((lp2 * 0.65 + sub_hum) * 0.45);
    }
    // Seamless 0.25s boundary crossfade for click-free looping
    let fade_samples = (0.25 * SAMPLE_RATE as f64) as usize;
    if raw.len() > fade_samples * 2 {
        for i in 0..fade_samples {
            let alpha = i as f64 / fade_samples as f64;
            let tail_idx = raw.len() - fade_samples + i;
            let head = raw[i];
            let tail = raw[tail_idx];
            raw[i] = head * alpha + tail * (1.0 - alpha);
            raw[tail_idx] = tail * (1.0 - alpha);
        }
    }
    raw
}

fn synth_comedy_pop(duration_s: f64) -> Vec<f64> {
    let n = (duration_s * SAMPLE_RATE as f64) as usize;
    let mut phase = 0.0f64;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let sec = i as f64 / SAMPLE_RATE as f64;
        let t = i as f64 / (n.saturating_sub(1).max(1)) as f64;
        let freq = 260.0 + 720.0 * (1.0 - (-sec * 38.0).exp());
        phase += 2.0 * PI * freq / SAMPLE_RATE as f64;
        let env = (sec / 0.004).min(1.0) * (-sec * 24.0).exp() * if t > 0.88 { (1.0 - t) / 0.12 } else { 1.0 };
        out.push((phase.sin() + 0.18 * (phase * 2.0).sin()) * env * 0.75);
    }
    out
}

fn synth_record_scratch(duration_s: f64) -> Vec<f64> {
    let n = (duration_s * SAMPLE_RATE as f64) as usize;
    let mut rng = XorShift64(0x5C4A_7C40);
    let mut phase = 0.0f64;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let t = i as f64 / (n.saturating_sub(1).max(1)) as f64;
        let freq = if t < 0.35 {
            720.0 - 520.0 * (t / 0.35)
        } else if t < 0.70 {
            200.0 + 440.0 * ((t - 0.35) / 0.35)
        } else {
            640.0 - 510.0 * ((t - 0.70) / 0.30)
        };
        phase += 2.0 * PI * freq / SAMPLE_RATE as f64;
        let saw_approx = phase.sin() + 0.45 * (phase * 2.0).sin() + 0.25 * (phase * 3.0).sin();
        let needle_grit = rng.next_bipolar() * 0.18;
        let env = (t / 0.04).min(1.0) * (1.0 - t).powf(0.65);
        out.push((saw_approx * 0.48 + needle_grit) * env * 0.85);
    }
    out
}

fn synth_curiosity_ding(duration_s: f64) -> Vec<f64> {
    let n = (duration_s * SAMPLE_RATE as f64) as usize;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let sec = i as f64 / SAMPLE_RATE as f64;
        let t = i as f64 / (n.saturating_sub(1).max(1)) as f64;
        let f1 = (2.0 * PI * 880.0 * sec).sin() * (-sec * 7.5).exp();
        let f2 = 0.45 * (2.0 * PI * 1318.5 * sec).sin() * (-sec * 10.0).exp();
        let f3 = 0.22 * (2.0 * PI * 1760.0 * sec).sin() * (-sec * 14.0).exp();
        let attack = (sec / 0.004).min(1.0);
        let tail = if t > 0.90 { (1.0 - t) / 0.10 } else { 1.0 };
        out.push((f1 + f2 + f3) * attack * tail * 0.65);
    }
    out
}

fn synthesize_sfx_samples(kind: SfxKind) -> Vec<f64> {
    let dur_s = kind.default_duration_ms() as f64 / 1000.0;
    match kind {
        SfxKind::WhooshFast => synth_whoosh(dur_s, 0.22, 0.08, 0x5EED_101),
        SfxKind::WhooshDeep => synth_whoosh(dur_s, 0.11, 0.28, 0x5EED_202),
        SfxKind::RiserTension => synth_riser_tension(dur_s),
        SfxKind::SubBoom => synth_sub_boom(dur_s),
        SfxKind::CameraShutter => synth_camera_shutter(dur_s),
        SfxKind::PaperSlide => synth_paper_slide(dur_s),
        SfxKind::PopTick => synth_pop_tick(dur_s),
        SfxKind::AmbienceCinemaBed => synth_ambience_cinema_bed(dur_s),
        SfxKind::ComedyPop => synth_comedy_pop(dur_s),
        SfxKind::RecordScratch => synth_record_scratch(dur_s),
        SfxKind::CuriosityDing => synth_curiosity_ding(dur_s),
    }
}

#[derive(Deserialize)]
struct Recording {
    key: String,
    file: PathBuf,
    default_volume: Option<f64>,
}

fn library() -> Result<HashMap<SfxKind, (PathBuf, f64)>> {
    use SfxKind::*;
    let manifest = std::env::var_os("CINECORE_SFX_MANIFEST")
        .map(PathBuf::from).unwrap_or_else(|| "assets/sfx/manifest.json".into());
    let mut result = HashMap::new();
    if !manifest.is_file() { return Ok(result); }
    let records: Vec<Recording> = serde_json::from_slice(&fs::read(&manifest)?)?;
    for item in records {
        let key = item.key.as_str();
        let kind = match key {
            "riser" => RiserTension,
            "impact-bass-1" | "impact-bass-2" | "braaam" => SubBoom,
            "whoosh-short" => WhooshFast, "whoosh-cinematic" => WhooshDeep,
            "shutter" => CameraShutter, "paper" | "marker-sweep" => PaperSlide,
            "click-soft" => PopTick, "pop" => ComedyPop, "chime" | "radar-ping" => CuriosityDing,
            "ambience" => AmbienceCinemaBed,
            _ => match SfxKind::ALL.into_iter().find(|k| k.file_stem()==key) {
                Some(k) => k, None => continue,
            }
        };
        let file = manifest.parent().unwrap_or(Path::new(".")).join(item.file);
        if file.is_file() {
            let path = fs::canonicalize(&file)?.to_string_lossy().trim_start_matches(r"\\?\").to_owned();
            result.entry(kind).or_insert((PathBuf::from(path),item.default_volume.unwrap_or(0.35).clamp(0.0,1.0)));
        }
    }
    Ok(result)
}

/// Resolve user custom SFX files (`<stem>.{wav,mp3,m4a}`) or synthesize clean procedural studio WAVs.
pub fn ensure_sfx_pack(sfx_dir: &Path) -> Result<SfxPack> {
    fs::create_dir_all(sfx_dir)?;
    let mut files = HashMap::new();
    let mut gains = HashMap::new();
    let recordings = library()?;

    for kind in SfxKind::ALL {
        if let Some((path,gain))=recordings.get(&kind) {
            files.insert(kind,path.clone());
            gains.insert(kind,*gain);
            continue;
        }
        let stem = kind.file_stem();
        let mut custom_found: Option<PathBuf> = None;
        for ext in ["mp3", "m4a", "wav"] {
            let cand = sfx_dir.join(format!("{stem}.{ext}"));
            if cand.is_file() && fs::metadata(&cand).map(|m| m.len()).unwrap_or(0) > 1024 {
                custom_found = Some(cand);
                break;
            }
        }
        let path = if let Some(existing) = custom_found {
            existing
        } else {
            let wav = sfx_dir.join(format!("{stem}.wav"));
            let samples = synthesize_sfx_samples(kind);
            write_wav_mono_i16(&wav, SAMPLE_RATE, &samples)?;
            wav
        };
        files.insert(kind, path);
    }

    Ok(SfxPack { files, gains })
}
