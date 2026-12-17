use anyhow::Result;
use cinecore_ir::{BeatTier, MediaAtom, StoryNode};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::f64::consts::PI;
use std::fs;
use std::path::{Path, PathBuf};

const SAMPLE_RATE: u32 = 44_100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FoleyKind {
    KeyboardTyping,
    PaperRustle,
    OceanWind,
    CityTraffic,
    RadarSonar,
    CrowdAmbience,
    HeartbeatPulse,
    ProjectorReel,
}

impl FoleyKind {
    pub const ALL: [FoleyKind; 8] = [
        FoleyKind::KeyboardTyping,
        FoleyKind::PaperRustle,
        FoleyKind::OceanWind,
        FoleyKind::CityTraffic,
        FoleyKind::RadarSonar,
        FoleyKind::CrowdAmbience,
        FoleyKind::HeartbeatPulse,
        FoleyKind::ProjectorReel,
    ];

    pub fn file_stem(self) -> &'static str {
        match self {
            FoleyKind::KeyboardTyping => "foley_keyboard_typing",
            FoleyKind::PaperRustle => "foley_paper_rustle",
            FoleyKind::OceanWind => "foley_ocean_wind",
            FoleyKind::CityTraffic => "foley_city_traffic",
            FoleyKind::RadarSonar => "foley_radar_sonar",
            FoleyKind::CrowdAmbience => "foley_crowd_ambience",
            FoleyKind::HeartbeatPulse => "foley_heartbeat_pulse",
            FoleyKind::ProjectorReel => "foley_projector_reel",
        }
    }

    pub fn default_duration_ms(self) -> u64 {
        match self {
            FoleyKind::KeyboardTyping => 3_200,
            FoleyKind::PaperRustle => 1_800,
            FoleyKind::OceanWind => 4_200,
            FoleyKind::CityTraffic => 4_000,
            FoleyKind::RadarSonar => 3_000,
            FoleyKind::CrowdAmbience => 4_000,
            FoleyKind::HeartbeatPulse => 3_200,
            FoleyKind::ProjectorReel => 3_500,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FoleyCue {
    pub kind: FoleyKind,
    pub start_ms: u64,
    pub duration_ms: u64,
    pub volume: f64,
    pub beat_id: usize,
    pub reason: String,
}

#[derive(Debug, Clone)]
pub struct FoleyPack {
    pub files: HashMap<FoleyKind, PathBuf>,
}

impl FoleyPack {
    pub fn path_for(&self, kind: FoleyKind) -> Option<&Path> {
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

fn edge_fade(i: usize, n: usize, fade_samples: usize) -> f64 {
    let fin = ((i + 1) as f64 / fade_samples.max(1) as f64).min(1.0);
    let fout = (n.saturating_sub(i) as f64 / fade_samples.max(1) as f64).min(1.0);
    fin.min(fout)
}

fn synth_keyboard_typing(dur_ms: u64) -> Vec<f64> {
    let n = ((dur_ms as f64 / 1000.0) * SAMPLE_RATE as f64) as usize;
    let mut out = vec![0.0; n];
    let mut rng = XorShift64(0x9E37_79B9_7F4A_7C15);
    let mut cur = (SAMPLE_RATE as usize) / 20;
    while cur + 1400 < n {
        let amp = 0.28 + 0.14 * (rng.next_bipolar() * 0.5 + 0.5);
        let pitch = 1400.0 + 700.0 * rng.next_bipolar();
        for k in 0..900 {
            let t = k as f64 / SAMPLE_RATE as f64;
            let click = (2.0 * PI * pitch * t).sin() * (-t * 95.0).exp()
                + 0.45 * rng.next_bipolar() * (-t * 140.0).exp();
            out[cur + k] += click * amp;
        }
        let gap = ((0.095 + 0.045 * rng.next_bipolar()) * SAMPLE_RATE as f64).max(2400.0) as usize;
        cur += gap;
    }
    for (i, s) in out.iter_mut().enumerate() {
        *s *= edge_fade(i, n, 1200);
    }
    out
}

fn synth_paper_rustle(dur_ms: u64) -> Vec<f64> {
    let n = ((dur_ms as f64 / 1000.0) * SAMPLE_RATE as f64) as usize;
    let mut out = Vec::with_capacity(n);
    let mut rng = XorShift64(0xBADC_0FFE_E123_4567);
    let mut lp = 0.0;
    let mut prev_in = 0.0;
    let mut hp = 0.0;
    for i in 0..n {
        let t = i as f64 / SAMPLE_RATE as f64;
        let mod_env = (0.35 + 0.65 * (2.0 * PI * 3.1 * t).sin().abs()) * (0.6 + 0.4 * (2.0 * PI * 0.8 * t).sin().abs());
        let wn = rng.next_bipolar();
        hp = 0.86 * (hp + wn - prev_in);
        prev_in = wn;
        lp += 0.35 * (hp - lp);
        out.push(lp * mod_env * 0.42 * edge_fade(i, n, 1800));
    }
    out
}

fn synth_ocean_wind(dur_ms: u64) -> Vec<f64> {
    let n = ((dur_ms as f64 / 1000.0) * SAMPLE_RATE as f64) as usize;
    let mut out = Vec::with_capacity(n);
    let mut rng = XorShift64(0x1357_2468_ABCD_EF01);
    let mut lp1 = 0.0;
    let mut lp2 = 0.0;
    for i in 0..n {
        let t = i as f64 / SAMPLE_RATE as f64;
        let swell = 0.45 + 0.55 * (0.5 + 0.5 * (2.0 * PI * 0.32 * t).sin());
        let cutoff = 0.015 + 0.035 * swell;
        lp1 += cutoff * (rng.next_bipolar() - lp1);
        lp2 += (cutoff * 1.6) * (lp1 - lp2);
        out.push(lp2 * swell * 0.95 * edge_fade(i, n, 4000));
    }
    out
}

fn synth_city_traffic(dur_ms: u64) -> Vec<f64> {
    let n = ((dur_ms as f64 / 1000.0) * SAMPLE_RATE as f64) as usize;
    let mut out = Vec::with_capacity(n);
    let mut rng = XorShift64(0x5555_1234_9999_AAAA);
    let mut lp = 0.0;
    for i in 0..n {
        let t = i as f64 / SAMPLE_RATE as f64;
        lp += 0.025 * (rng.next_bipolar() - lp);
        let hum = 0.05 * (2.0 * PI * 68.0 * t).sin() + 0.03 * (2.0 * PI * 114.0 * t).sin();
        let pass = (1.0 + 0.35 * (2.0 * PI * 0.55 * t).sin()).clamp(0.4, 1.4);
        out.push((lp * 1.1 + hum) * pass * 0.55 * edge_fade(i, n, 3500));
    }
    out
}

fn synth_radar_sonar(dur_ms: u64) -> Vec<f64> {
    let n = ((dur_ms as f64 / 1000.0) * SAMPLE_RATE as f64) as usize;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let t = i as f64 / SAMPLE_RATE as f64;
        let cycle = t % 1.25;
        let ping = if cycle < 0.75 {
            (2.0 * PI * 1180.0 * cycle).sin() * (-cycle * 5.2).exp() * 0.38
        } else {
            0.0
        };
        let carrier = 0.02 * (2.0 * PI * 75.0 * t).sin();
        out.push((ping + carrier) * edge_fade(i, n, 1800));
    }
    out
}

fn synth_crowd_ambience(dur_ms: u64) -> Vec<f64> {
    let n = ((dur_ms as f64 / 1000.0) * SAMPLE_RATE as f64) as usize;
    let mut out = Vec::with_capacity(n);
    let mut rng = XorShift64(0x7777_8888_1111_2222);
    let mut bp_lo = 0.0;
    let mut bp_hi = 0.0;
    for i in 0..n {
        let t = i as f64 / SAMPLE_RATE as f64;
        let wn = rng.next_bipolar();
        bp_lo += 0.08 * (wn - bp_lo);
        bp_hi += 0.012 * (bp_lo - bp_hi);
        let chatter = (bp_lo - bp_hi) * (0.75 + 0.25 * (2.0 * PI * 1.7 * t).sin());
        out.push(chatter * 1.1 * edge_fade(i, n, 3500));
    }
    out
}

fn synth_heartbeat_pulse(dur_ms: u64) -> Vec<f64> {
    let n = ((dur_ms as f64 / 1000.0) * SAMPLE_RATE as f64) as usize;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let t = i as f64 / SAMPLE_RATE as f64;
        let beat_t = t % 0.85;
        let lub = (2.0 * PI * 54.0 * beat_t).sin() * (-beat_t * 18.0).exp() * 0.55;
        let dub_t = (beat_t - 0.22).max(0.0);
        let dub = if beat_t >= 0.22 {
            (2.0 * PI * 48.0 * dub_t).sin() * (-dub_t * 20.0).exp() * 0.42
        } else {
            0.0
        };
        out.push((lub + dub) * edge_fade(i, n, 1500));
    }
    out
}

fn synth_projector_reel(dur_ms: u64) -> Vec<f64> {
    let n = ((dur_ms as f64 / 1000.0) * SAMPLE_RATE as f64) as usize;
    let mut out = Vec::with_capacity(n);
    let mut rng = XorShift64(0xCAFE_BABE_9012_3456);
    let mut lp = 0.0;
    let step = SAMPLE_RATE as usize / 18; // 18 fps vintage shutter click
    for i in 0..n {
        let t = i as f64 / SAMPLE_RATE as f64;
        lp += 0.09 * (rng.next_bipolar() - lp);
        let phase = (i % step) as f64 / SAMPLE_RATE as f64;
        let tick = (2.0 * PI * 520.0 * phase).sin() * (-phase * 150.0).exp() * 0.22;
        let motor = 0.04 * (2.0 * PI * 96.0 * t).sin();
        out.push((lp * 0.16 + tick + motor) * edge_fade(i, n, 2200));
    }
    out
}

pub fn ensure_foley_pack(dir: &Path) -> Result<FoleyPack> {
    fs::create_dir_all(dir)?;
    let mut files = HashMap::new();
    for kind in FoleyKind::ALL {
        let p = dir.join(format!("{}.wav", kind.file_stem()));
        if !p.is_file() {
            let d = kind.default_duration_ms();
            let samples = match kind {
                FoleyKind::KeyboardTyping => synth_keyboard_typing(d),
                FoleyKind::PaperRustle => synth_paper_rustle(d),
                FoleyKind::OceanWind => synth_ocean_wind(d),
                FoleyKind::CityTraffic => synth_city_traffic(d),
                FoleyKind::RadarSonar => synth_radar_sonar(d),
                FoleyKind::CrowdAmbience => synth_crowd_ambience(d),
                FoleyKind::HeartbeatPulse => synth_heartbeat_pulse(d),
                FoleyKind::ProjectorReel => synth_projector_reel(d),
            };
            write_wav_mono_i16(&p, SAMPLE_RATE, &samples)?;
        }
        files.insert(kind, p);
    }
    Ok(FoleyPack { files })
}

/// Match bilingual (EN + VI) scene context & audio tags to an appropriate diegetic Foley soundscape.
/// Returns `None` on `BeatTier::Quote` so foley never clashes with original dialogue.
pub fn match_diegetic_foley(
    node: &StoryNode,
    atom: Option<&MediaAtom>,
) -> Option<(FoleyKind, f32, String)> {
    match_window_foley(node,atom,None)
}

pub(crate) fn match_window_foley(node:&StoryNode,atom:Option<&MediaAtom>,range:Option<(u64,u64)>)->Option<(FoleyKind,f32,String)>{
    if node.tier == BeatTier::Quote || node.is_breather || node.channel.eq_ignore_ascii_case("gfx") {
        return None;
    }
    // The movie title and the narration describe the topic, not what
    // makes a sound in this shot. Use scene-local evidence and word boundaries.
    // A query can describe material that was never found. At export, require
    // a tag, detected object or reviewed action on the actual selected shot.
    let mut evidence = if atom.is_some() { Vec::new() } else { vec![node.effective_cue()] };
    if let Some(a) = atom {
        if a.is_photo() || a.has_lip_flap { return None; }
        if let Some(sync)=&node.direction.sync {
            // Only the actual timed event can motivate this foreground sound.
            if node.action_ms().is_err() || !node.can_place(a){return None;}
            evidence.push(sync.event.clone());
        } else {
        if let Some((start,end))=range{
            evidence.extend(a.sound_window(start,end).tags.into_iter().map(str::to_owned));
        }else{evidence.extend(a.audio_tags.iter().cloned());}
        evidence.extend(a.detected_objects.iter().filter(|o| o.score >= 0.50).map(|o| o.label.clone()));
        if let Some(sc) = &a.scene_card {
            if !sc.auto_inferred { evidence.push(sc.literal_action.clone()); }
        }
        }
    }
    let normalized = |s: &str| format!(" {} ", s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty())
        .collect::<Vec<_>>().join(" "));
    let contexts: Vec<_> = evidence.iter().map(|s| normalized(s)).collect();

    let rules: &[(FoleyKind, f32, &[&str], &str)] = &[
        (
            FoleyKind::RadarSonar,
            0.09,
            &["radar screen", "sonar", "ping", "pings", "màn hình radar", "tín hiệu radar"],
            "diegetic_radar_sonar",
        ),
        (
            FoleyKind::KeyboardTyping,
            0.08,
            &["keyboard", "typing", "keystrokes", "bàn phím", "gõ phím"],
            "diegetic_keyboard",
        ),
        (
            FoleyKind::PaperRustle,
            0.09,
            &["newspaper", "document", "dossier", "report", "classified", "letter", "tài liệu", "hồ sơ", "báo chí", "văn bản", "passport", "hộ chiếu", "paper"],
            "diegetic_paper_dossier",
        ),
        (
            FoleyKind::OceanWind,
            0.08,
            &["ocean", "sea", "waves", "island", "beach", "water", "storm", "wind", "đại dương", "biển", "sóng", "bãi biển", "hòn đảo"],
            "diegetic_ocean_wind",
        ),
        (
            FoleyKind::CityTraffic,
            0.07,
            &["traffic", "highway", "busy street", "cars", "xe cộ", "dòng xe"],
            "diegetic_city_traffic",
        ),
        (
            FoleyKind::CrowdAmbience,
            0.07,
            &["crowd", "protest", "đám đông", "biểu tình"],
            "diegetic_crowd",
        ),
        (
            FoleyKind::HeartbeatPulse,
            0.09,
            &["heartbeat", "nhịp tim"],
            "diegetic_heartbeat",
        ),
        (
            FoleyKind::ProjectorReel,
            0.07,
            &["projector", "film reel", "máy chiếu"],
            "diegetic_archival_reel",
        ),
    ];

    for (kind, vol, kws, tag) in rules {
        if let Some(hit) = kws.iter().find(|k| {
            let key = normalized(k);
            contexts.iter().any(|s| s.contains(&key))
        }) {
            return Some((*kind, *vol, format!("{tag} ({hit})")));
        }
    }
    None
}
