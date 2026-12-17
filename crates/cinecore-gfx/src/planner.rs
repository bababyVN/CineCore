use cinecore_audio::VoiceProsodyProfile;
use cinecore_hunter::{ArticleEvidence, UniversalHuntIndex};
use cinecore_ir::{BeatTier, CartridgeSpec, MediaAtom, Mood, SolvedTimeline, VaultStore};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::sync::OnceLock;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PunchInCue {
    pub beat_id: usize,
    pub start_ms: u64,
    pub duration_ms: u64,
    pub peak_scale: f64,
    pub hold_ms: u64,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KineticCallout {
    pub beat_id: usize,
    pub start_ms: u64,
    pub duration_ms: u64,
    pub text: String,
    pub style: String, // "big_number" | "year_stamp" | "keyword_pop"
    pub color_rgb: [f64; 3],
    pub font_size: f64,
    pub pos_x: f64,
    pub pos_y: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SplitScreenCue {
    pub beat_id: usize,
    pub start_ms: u64,
    pub duration_ms: u64,
    pub subject_label: String,
    pub then_uri: String,
    pub then_start_ms: u64,
    pub now_uri: String,
    pub now_start_ms: u64,
    pub left_badge: String,
    pub right_badge: String,
    #[serde(default)]
    pub rendered_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewspaperCardCue {
    pub beat_id: usize,
    pub start_ms: u64,
    pub duration_ms: u64,
    pub domain: String,
    pub headline: String,
    #[serde(default)]
    pub published_date: String,
    #[serde(default)]
    pub snippet: String,
    #[serde(default)]
    pub highlight_phrase: String,
    #[serde(default)]
    pub rendered_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HtmlGfxCue {
    pub beat_id: usize,
    pub start_ms: u64,
    pub duration_ms: u64,
    pub html_path: String,
    #[serde(default)]
    pub transparent: bool,
    #[serde(default)]
    pub rendered_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GfxStats {
    pub total_punch_ins: usize,
    pub total_kinetic_callouts: usize,
    pub total_split_screens: usize,
    pub total_newspaper_cards: usize,
    pub visual_interrupts_per_min: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MotionGfxPlan {
    pub project_name: String,
    #[serde(default)]
    pub punch_ins: Vec<PunchInCue>,
    #[serde(default)]
    pub kinetic_callouts: Vec<KineticCallout>,
    #[serde(default)]
    pub split_screens: Vec<SplitScreenCue>,
    #[serde(default)]
    pub newspaper_cards: Vec<NewspaperCardCue>,
    #[serde(default)]
    pub html_overlays: Vec<HtmlGfxCue>,
    pub stats: GfxStats,
}

impl MotionGfxPlan {
    pub fn load(path: &Path) -> anyhow::Result<Self> {
        let raw = fs::read_to_string(path)?;
        Ok(serde_json::from_str(raw.trim_start_matches('\u{feff}'))?)
    }

    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        if let Some(p) = path.parent() {
            fs::create_dir_all(p)?;
        }
        fs::write(path, serde_json::to_string_pretty(self)?)?;
        Ok(())
    }

    pub fn recompute_stats(&mut self, total_duration_ms: u64) {
        let total = self.punch_ins.len()
            + self.kinetic_callouts.len()
            + self.split_screens.len()
            + self.newspaper_cards.len()
            + self.html_overlays.len();
        let mins = (total_duration_ms as f64 / 60_000.0).max(0.01);
        self.stats = GfxStats {
            total_punch_ins: self.punch_ins.len(),
            total_kinetic_callouts: self.kinetic_callouts.len(),
            total_split_screens: self.split_screens.len(),
            total_newspaper_cards: self.newspaper_cards.len(),
            visual_interrupts_per_min: total as f64 / mins,
        };
    }
}

fn atom_scope(atom: &MediaAtom) -> String {
    atom.tags
        .iter()
        .find(|t| t.starts_with("char_") || t.starts_with("scope_"))
        .cloned()
        .unwrap_or_default()
}

fn extract_kinetic_callout(narration: &str) -> Option<(String, String, [f64; 3], f64)> {
    static STAT_RE: OnceLock<Regex> = OnceLock::new();
    static YEAR_RE: OnceLock<Regex> = OnceLock::new();
    let stat_re = STAT_RE.get_or_init(|| {
        Regex::new(r"(?i)(\$?\d[\d.,]*\s*(?:million|billion|thousand|triệu|tỷ|nghìn|kilograms?|pounds?|kg|meters?|hours?|feet|miles?|mph|%|years?|năm|M\+|K\+|oscars?|awards?))").unwrap()
    });
    let year_re = YEAR_RE.get_or_init(|| Regex::new(r"\b(19[5-9]\d|20[0-2]\d)\b").unwrap());

    if let Some(cap) = stat_re.captures(narration) {
        let raw = cap.get(1)?.as_str().trim();
        let up = raw.to_ascii_uppercase();
        return Some((up, "big_number".into(), [0.98, 0.82, 0.18], 11.5));
    }
    if let Some(cap) = year_re.captures(narration) {
        let y = cap.get(1)?.as_str().trim().to_string();
        return Some((y, "year_stamp".into(), [0.96, 0.96, 0.98], 10.5));
    }
    None
}

fn callout_window(n:&cinecore_ir::StoryNode,text:&str,recorded:bool)->Option<(u64,u64)>{
    // Repeated numbers with no unambiguous occurrence stay off the screen.
    let start=match n.phrase_ms(text,None) {
        Some(local)=>n.start_ms+local,
        None if recorded || !n.words.is_empty()=>return None,
        None=>n.start_ms,
    };
    let duration=n.end_ms.saturating_sub(start).min(2600);
    (duration>=900).then_some((start,duration))
}

fn match_article_evidence<'a>(
    node_text: &str,
    evidences: &'a [ArticleEvidence],
    used_urls: &HashSet<String>,
) -> Option<&'a ArticleEvidence> {
    let low = node_text.to_lowercase();
    let tokens: HashSet<&str> = low
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| t.len() >= 4)
        .filter(|t| !matches!(*t, "that" | "with" | "from" | "this" | "about" | "today"))
        .collect();
    if tokens.is_empty() {
        return None;
    }

    let mut best: Option<(usize, &ArticleEvidence)> = None;
    for ev in evidences {
        if used_urls.contains(&ev.url) || ev.headline.trim().is_empty() || ev.domain.trim().is_empty()
            || !(ev.url.starts_with("https://") || ev.url.starts_with("http://")) {
            continue;
        }
        let host=ev.url.split_once("://").map(|(_,s)|s).unwrap_or("").split(['/', '?','#']).next().unwrap_or("")
            .split(':').next().unwrap_or("").trim_end_matches('.').to_lowercase();
        let domain=ev.domain.trim().trim_end_matches('.').to_lowercase();
        if host.trim_start_matches("www.")!=domain.trim_start_matches("www.") || host.contains('@') {continue;}
        let hay = format!("{} {}", ev.headline, ev.snippet).to_lowercase();
        let in_article:HashSet<&str>=hay.split(|c:char|!c.is_alphanumeric()).collect();
        let hits=tokens.intersection(&in_article).count();
        if hits >= 2 && best.map(|(bh, _)| hits > bh).unwrap_or(true) {
            best = Some((hits, ev));
        }
    }
    best.map(|(_, ev)| ev)
}

pub fn build_motion_gfx_plan(
    tl: &SolvedTimeline,
    vault: &VaultStore,
    cartridge: &CartridgeSpec,
    prosody: Option<&VoiceProsodyProfile>,
    hunt_index: Option<&UniversalHuntIndex>,
) -> MotionGfxPlan {
    let atom_map: HashMap<&str, &MediaAtom> = vault
        .atoms
        .iter()
        .map(|a| (a.atom_id.as_str(), a))
        .collect();

    // Index best fallback `then` atom per scope from vault in case NOW appears without prior timeline THEN
    let mut vault_then_by_scope: HashMap<String, &MediaAtom> = HashMap::new();
    for a in &vault.atoms {
        if a.clean && a.phase == "then" && Path::new(&a.uri).is_file() {
            let sc = atom_scope(a);
            if !sc.is_empty() {
                vault_then_by_scope.entry(sc).or_insert(a);
            }
        }
    }

    let mut timeline_then_by_scope: HashMap<String, &MediaAtom> = HashMap::new();
    let mut split_done_scopes: HashSet<String> = HashSet::new();
    let mut used_ev_urls: HashSet<String> = HashSet::new();

    let mut split_screens: Vec<SplitScreenCue> = Vec::new();
    let mut newspaper_cards: Vec<NewspaperCardCue> = Vec::new();
    let mut kinetic_callouts: Vec<KineticCallout> = Vec::new();
    let mut punch_ins: Vec<PunchInCue> = Vec::new();

    let mut last_split_ms: Option<u64> = None;
    let mut last_card_ms: Option<u64> = None;
    let mut last_callout_ms: Option<u64> = None;
    let mut last_punch_ms: Option<u64> = None;
    let mut total_duration_ms = 0u64;

    let edits=cinecore_ir::edit_decisions(tl,vault,cartridge);
    let prosody=prosody.filter(|p|p.duration_ms.abs_diff(tl.nodes.last().map_or(0,|s|s.node.end_ms))<=50 &&
        (p.voice_path.is_empty() || p.voice_path==tl.voice_path));
    let evidences = hunt_index.map(|h| h.evidences.as_slice()).unwrap_or(&[]);

    for (idx, sn) in tl.nodes.iter().enumerate() {
        let n = &sn.node;
        let dur_ms = n.duration_ms();
        total_duration_ms = total_duration_ms.max(n.end_ms);

        let atom_opt = sn.chosen_atom_id.as_deref().and_then(|id| atom_map.get(id).copied());
        let scope = n
            .required_scope
            .clone()
            .filter(|s| !s.is_empty())
            .or_else(|| atom_opt.map(atom_scope))
            .unwrap_or_default();

        if let Some(atom) = atom_opt {
            if atom.phase == "then" && !scope.is_empty() && Path::new(&atom.uri).is_file() {
                timeline_then_by_scope.entry(scope.clone()).or_insert(atom);
            }
        }

        let edit=&edits[idx];
        if edit.protect_picture || edit.dissolve_ms>0 {continue;}
        let mut beat_has_overlay_card = false;

        // 1. THEN | NOW Split-Screen on `then -> now` transitions (max 12 per video, >= 20s spacing)
        if idx > 0 && !n.is_title_card && split_screens.len() < 12 && dur_ms >= 2200 {
            let split_cd_ok = last_split_ms.map(|t| n.start_ms >= t + 20_000).unwrap_or(true);
            let is_now_beat = n.required_phase.as_deref() == Some("now")
                || atom_opt.map(|a| a.phase == "now").unwrap_or(false);
            if split_cd_ok && is_now_beat && !scope.is_empty() && !split_done_scopes.contains(&scope) {
                if let (Some(then_atom), Some(now_atom)) = (
                    timeline_then_by_scope.get(&scope).or_else(|| vault_then_by_scope.get(&scope)).copied(),
                    atom_opt,
                ) {
                    if Path::new(&then_atom.uri).is_file()
                        && Path::new(&now_atom.uri).is_file()
                        && then_atom.uri != now_atom.uri
                    {
                        let label = if !n.section_title.is_empty() {
                            n.section_title.clone()
                        } else if !n.lower_third_label.is_empty() {
                            n.lower_third_label.clone()
                        } else {
                            scope.clone()
                        };
                        split_screens.push(SplitScreenCue {
                            beat_id: n.id,
                            start_ms: n.start_ms,
                            duration_ms: dur_ms.min(4_200),
                            subject_label: label,
                            then_uri: then_atom.uri.clone(),
                            then_start_ms: then_atom.start_ms,
                            now_uri: now_atom.uri.clone(),
                            now_start_ms: now_atom.start_ms,
                            left_badge: "THEN".into(),
                            right_badge: "NOW".into(),
                            rendered_path: String::new(),
                        });
                        split_done_scopes.insert(scope.clone());
                        last_split_ms = Some(n.start_ms);
                        beat_has_overlay_card = true;
                    }
                }
            }
        }

        // 2. Newspaper Evidence Highlight Card (>= 25s spacing, not colliding with title/split-screen)
        if !beat_has_overlay_card && !n.is_title_card && !n.is_section_start && newspaper_cards.len() < 10 && dur_ms >= 2200 {
            let card_cd_ok = last_card_ms.map(|t| n.start_ms >= t + 25_000).unwrap_or(true);
            if card_cd_ok {
                let search_ctx = format!("{} {} {}", n.section_title, n.visual_cue, n.narration);
                if let Some(ev) = match_article_evidence(&search_ctx, evidences, &used_ev_urls) {
                    used_ev_urls.insert(ev.url.clone());
                    newspaper_cards.push(NewspaperCardCue {
                        beat_id: n.id,
                        start_ms: n.start_ms,
                        duration_ms: dur_ms.min(3_800),
                        domain: ev.domain.clone(),
                        headline: ev.headline.clone(),
                        published_date: ev.published_date.clone(),
                        snippet: ev.snippet.clone(),
                        highlight_phrase: n.section_title.clone(),
                        rendered_path: String::new(),
                    });
                    last_card_ms = Some(n.start_ms);
                    beat_has_overlay_card = true;
                }
            }
        }

        // 3. Kinetic Callouts on T3 (>= 6.5s spacing)
        if !beat_has_overlay_card && !n.is_title_card && !n.is_section_start && dur_ms >= 1500 {
            let callout_cd_ok = last_callout_ms.map(|t| n.start_ms >= t + 6_500).unwrap_or(true);
            if callout_cd_ok {
                if let Some((text, style, color_rgb, font_size)) = extract_kinetic_callout(&n.narration) {
                    if let Some((start_ms,duration_ms))=callout_window(n,&text,!tl.voice_path.trim().is_empty()) {
                    kinetic_callouts.push(KineticCallout {
                        beat_id: n.id,
                        start_ms,
                        duration_ms,
                        text,
                        style,
                        color_rgb,
                        font_size,
                        pos_x: 0.42,
                        pos_y: 0.56,
                    });
                    last_callout_ms = Some(start_ms);
                    beat_has_overlay_card=true;
                    }
                }
            }
        }

        // 4. Subtle Hero Slow-Push Keyframes on V1 (>= 45.0s spacing, Hero beats only, skipped for GFX)
        if !beat_has_overlay_card
            && !n.channel.eq_ignore_ascii_case("gfx")
            && n.tier == BeatTier::Hero
            && dur_ms >= 2000
        {
            let punch_cd_ok = last_punch_ms.map(|t| n.start_ms >= t + 45_000).unwrap_or(true);
            let is_hero_tense = matches!(n.mood, Mood::Tense | Mood::Action);
            let peak=prosody.into_iter().flat_map(|p|&p.emphasis_peaks)
                .filter(|pk|pk.delta_db>=7.5 && pk.time_ms>=n.start_ms+650 && pk.time_ms+160<=n.end_ms)
                .filter(|pk| !n.word_clock_current() || n.words.iter().any(|w|
                    (n.start_ms+w.start_ms..n.start_ms+w.end_ms).contains(&pk.time_ms)))
                .max_by(|a,b|a.delta_db.total_cmp(&b.delta_db)).map(|p|p.time_ms);
            let still=atom_opt.is_some_and(|a|!a.is_photo() && a.motion_energy<0.18 && a.crop_zoom<=1.35);
            if punch_cd_ok && still && (peak.is_some() || (is_hero_tense && tl.voice_path.trim().is_empty())) {
                punch_ins.push(PunchInCue {
                    beat_id: n.id,
                    start_ms: n.start_ms,
                    duration_ms: dur_ms,
                    peak_scale: if is_hero_tense {1.05}else{1.03},
                    hold_ms: peak.map(|at|n.end_ms-at).unwrap_or(900.min(dur_ms / 2)),
                    reason: if peak.is_none() {
                        "hero_tense_slow_push".into()
                    } else {
                        "voice_emphasis_slow_push".into()
                    },
                });
                last_punch_ms = Some(n.start_ms);
            }
        }
    }

    let mut plan = MotionGfxPlan {
        project_name: tl.project_name.clone(),
        punch_ins,
        kinetic_callouts,
        split_screens,
        newspaper_cards,
        html_overlays: Vec::new(),
        stats: GfxStats {
            total_punch_ins: 0,
            total_kinetic_callouts: 0,
            total_split_screens: 0,
            total_newspaper_cards: 0,
            visual_interrupts_per_min: 0.0,
        },
    };
    plan.recompute_stats(total_duration_ms);
    plan
}

#[cfg(test)]
mod editorial_tests {
    use super::*;
    use cinecore_ir::{StoryNode,WordTiming};

    #[test]
    fn editorial_number_appears_on_the_word_or_stays_offscreen(){
        let mut n=StoryNode{start_ms:3000,end_ms:7500,narration:"Có 62 người".into(),
            words:[("Có",0),("62",1360),("người",2200)].iter().map(|&(word,t)|
                WordTiming{word:word.into(),start_ms:t,end_ms:t+350}).collect(),..Default::default()};
        assert_eq!(callout_window(&n,"62",true),Some((4360,2600)));
        n.narration="Có 62 người và 62 xe".into();
        assert_eq!(callout_window(&n,"62",true),None);
        n.words.clear();
        assert_eq!(callout_window(&n,"62",true),None);
    }

    #[test]
    fn editorial_article_needs_distinct_matching_words_and_a_consistent_source(){
        let ev=ArticleEvidence{url:"https://news.example.org/article".into(),domain:"other.example.org".into(),
            headline:"Voyager returns data".into(),published_date:String::new(),snippet:"Probe update".into(),
            lead_image_url:String::new(),extra_images:vec![],video_urls:vec![]};
        let mut pool=[ev];
        let used=HashSet::new();
        assert!(match_article_evidence("Voyager data",&pool,&used).is_none());
        pool[0].domain="news.example.org".into();
        assert!(match_article_evidence("Voyager Voyager",&pool,&used).is_none());
        assert!(match_article_evidence("Voyager data",&pool,&used).is_some());
        assert!(match_article_evidence("Voyager data",&[],&used).is_none());
        assert!(match_article_evidence("Voyager data",&pool,&HashSet::from([pool[0].url.clone()])).is_none());
    }
}
