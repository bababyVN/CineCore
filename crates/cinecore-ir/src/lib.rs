use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::Path;

pub mod dialogue;
mod sound_window;
pub use sound_window::{AudioSpan,SoundWindow};
pub use dialogue::*;
pub mod editorial;
pub use editorial::*;
pub mod pacing;
pub mod chapters;
mod rhythm;
mod reading;
mod continuity;
pub use continuity::{cause_index,continuity,Continuity};
pub use reading::{StorySample,Reading,Performance};
pub use rhythm::{edit_decisions,EditDecision};
pub mod playback;
pub mod music;
pub use music::*;
pub mod style_dna;
pub use style_dna::{ShotSizeRatios, StyleDna};
pub mod planner;
pub use planner::{compile_blueprint_from_srt, parse_srt, SrtCue};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BeatTier {
    Hero,
    Quote,
    Broll,
}

impl Default for BeatTier {
    fn default() -> Self {
        Self::Broll
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaMode {
    Film,
    Photo,
    Interview,
    Auto,
}

impl Default for MediaMode {
    fn default() -> Self {
        Self::Auto
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mood {
    Reflective,
    Nostalgic,
    Tense,
    Action,
    Warm,
    Neutral,
    Funny,
    Curious,
    Sad,
    Upbeat,
}

impl Default for Mood {
    fn default() -> Self {
        Self::Neutral
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DirectorIntent {
    StandardBroll,
    HookCuriosity,
    ComedyPunchline,
    UpbeatFun,
    EmotionalBreathe,
    DramaticAction,
    ExplainerStory,
}

impl Default for DirectorIntent {
    fn default() -> Self {
        Self::StandardBroll
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContentBucket {
    Auto,
    CinematicBroll,
    RealEventSniper,
    ComedyReaction,
    ExplainerGfx,
    ArchivalPhoto,
    LocalVault,
}

impl Default for ContentBucket {
    fn default() -> Self {
        Self::Auto
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SceneCard {
    #[serde(default)]
    pub literal_action: String,
    #[serde(default)]
    pub vibes: Vec<String>,
    #[serde(default)]
    pub camera_movement: String,
    #[serde(default)]
    pub color_mood: String,
    #[serde(default)]
    pub aesthetic_score: f32,
    #[serde(default)]
    pub vlm_verified_clean: bool,
    #[serde(default)]
    pub best_for_intents: Vec<DirectorIntent>,
    #[serde(default)]
    pub composition: String,
    #[serde(default)]
    pub footage_type: String,
    #[serde(default)]
    pub lighting_mood: String,
    #[serde(default)]
    pub focal_balance: String,
    #[serde(default)]
    pub auto_inferred: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum ShotSize {
    CU,
    MS,
    WS,
    Unknown,
}

impl Default for ShotSize {
    fn default() -> Self {
        Self::Unknown
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VisualStrategy {
    #[default]
    Literal,
    Metaphor,
    IronicContrast,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct WordTiming {
    pub word: String,
    #[serde(default)]
    pub start_ms: u64,
    #[serde(default)]
    pub end_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OverlayElementSpec {
    pub template: String,
    #[serde(default)]
    pub data: serde_json::Value,
    #[serde(default)]
    pub theme: Option<String>,
    #[serde(default)]
    pub start_offset_ms: u64,
    #[serde(default)]
    pub duration_ms: Option<u64>,
    #[serde(default = "default_true")]
    pub transparent: bool,
}

impl Default for OverlayElementSpec {
    fn default() -> Self {
        Self {
            template: String::new(),
            data: serde_json::Value::Null,
            theme: None,
            start_offset_ms: 0,
            duration_ms: None,
            transparent: true,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StoryNode {
    #[serde(default, skip_serializing_if = "ShotDirection::is_empty")]
    pub direction: ShotDirection,
    pub id: usize,
    pub start_ms: u64,
    pub end_ms: u64,
    pub narration: String,
    #[serde(default)]
    pub visual_cue: String,
    #[serde(default)]
    pub tier: BeatTier,
    #[serde(default)]
    pub media_mode: MediaMode,
    #[serde(default)]
    pub mood: Mood,
    #[serde(default)]
    pub section_number: Option<u32>,
    #[serde(default)]
    pub section_title: String,
    #[serde(default)]
    pub is_hook: bool,
    #[serde(default)]
    pub is_title_card: bool,
    #[serde(default)]
    pub is_section_start: bool,
    #[serde(default)]
    pub lower_third_label: String,
    #[serde(default)]
    pub required_source_id: Option<String>,
    #[serde(default)]
    pub required_scope: Option<String>,
    #[serde(default)]
    pub required_phase: Option<String>,
    #[serde(default)]
    pub quote_keywords: Vec<String>,
    #[serde(default)]
    pub required_scene_id: Option<String>,
    #[serde(default)]
    pub preferred_scene_ids: Vec<String>,
    #[serde(default)]
    pub required_characters: Vec<String>,
    #[serde(default)]
    pub dense_2fps_action: bool,
    #[serde(default)]
    pub narrative_arc: Option<String>,
    #[serde(default)]
    pub intent: DirectorIntent,
    #[serde(default)]
    pub preferred_bucket: ContentBucket,
    #[serde(default)]
    pub j_cut_ms: u64,
    #[serde(default)]
    pub comedy_silence_ms: u64,
    #[serde(default)]
    pub target_color_mood: String,
    #[serde(default)]
    pub camera_focus: Option<[f32; 2]>,
    #[serde(default)]
    pub gfx_html_path: String,
    #[serde(default)]
    pub speed: f32,
    #[serde(default)]
    pub visual_block_id: Option<String>,
    #[serde(default)]
    pub channel: String,
    #[serde(default)]
    pub search_queries: Vec<SearchQuery>,
    #[serde(default)]
    pub pinned_atom_id: Option<String>,
    #[serde(default)]
    pub pre_pause_ms: u64,
    #[serde(default)]
    pub post_pause_ms: u64,
    #[serde(default)]
    pub visual_strategy: VisualStrategy,
    #[serde(default)]
    pub visual_mood: Option<Mood>,
    #[serde(default)]
    pub pack_id: Option<String>,
    #[serde(default)]
    pub overlay_track_target: Option<String>,
    #[serde(default)]
    pub overlay_track_label: Option<String>,
    #[serde(default)]
    pub overlay_track_mode: String,
    #[serde(default)]
    pub text_behind_subject: Option<String>,
    #[serde(default)]
    pub visual_subtext: String,
    #[serde(default)]
    pub is_breather: bool,
    #[serde(default)]
    pub quote_source_ms: Option<u64>,
    #[serde(default)]
    pub quote_duration_ms: Option<u64>,
    #[serde(default)]
    pub words: Vec<WordTiming>,
    #[serde(default)]
    pub overlay_elements: Vec<OverlayElementSpec>,
}

impl StoryNode {
    pub fn duration_ms(&self) -> u64 {
        self.end_ms.saturating_sub(self.start_ms)
    }

    pub fn effective_cue(&self) -> String {
        if self.explicit_evidence() {
            let mut subjects=self.direction.must_show.clone();
            if let Some(link)=&self.direction.sync {subjects.push(link.event.clone());}
            if !self.visual_cue.trim().is_empty() && self.visual_cue.trim()!=self.narration.trim() {
                subjects.push(self.visual_cue.trim().to_string());
            }
            return subjects.join(", ");
        }
        if self.visual_strategy!=VisualStrategy::Literal && !self.visual_subtext.trim().is_empty() {
            return self.visual_subtext.trim().to_owned();
        }
        if self.visual_cue.trim().is_empty() {
            self.narration.clone()
        } else {
            self.visual_cue.clone()
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DirectorBlueprint {
    #[serde(default)]
    pub premixed: bool,
    #[serde(default)]
    pub timeline_mode: TimelineMode,
    #[serde(default, alias = "breathers")]
    pub breather_blocks: Vec<BreatherBlock>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub music_structure: Option<MusicStructureMap>,
    pub project_name: String,
    pub video_title: String,
    #[serde(default = "default_watermark")]
    pub watermark_label: String,
    #[serde(default)]
    pub voice_path: String,
    #[serde(default)]
    pub srt_path: String,
    #[serde(default)]
    pub bgm_path: String,
    #[serde(default)]
    pub bgm_by_mood: HashMap<String, String>,
    #[serde(default)]
    pub language: String,
    #[serde(default)]
    pub aspect_ratio: String,
    pub nodes: Vec<StoryNode>,
}

fn default_watermark() -> String {
    "CINECORE".to_string()
}

impl DirectorBlueprint {
    pub fn load(path: &Path) -> Result<Self> {
        let raw = fs::read_to_string(path)
            .with_context(|| format!("Failed to read DirectorBlueprint: {}", path.display()))?;
        serde_json::from_str(raw.trim_start_matches('\u{feff}'))
            .with_context(|| format!("Invalid DirectorBlueprint JSON: {}", path.display()))
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(p) = path.parent() {
            fs::create_dir_all(p)?;
        }
        fs::write(path, serde_json::to_string_pretty(self)?)?;
        Ok(())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DetectedObject {
    pub label: String,
    #[serde(default)]
    pub score: f32,
    #[serde(default)]
    pub bbox: [f32; 4], // normalized [x1, y1, x2, y2] in 0..1
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MediaAtom {
    /// Original file time corresponding to local file time zero after a partial download.
    #[serde(default, skip_serializing_if="is_zero_ms")]
    pub source_origin_ms: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub visual_samples: Vec<VisualSample>,
    #[serde(default,skip_serializing_if="Vec::is_empty")]
    pub story_samples:Vec<StorySample>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub observations: Vec<VisualObservation>,
    #[serde(default,skip_serializing_if="Vec::is_empty")]
    pub source_observations: Vec<VisualObservation>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dialogue_spans: Vec<DialogueSpan>,
    #[serde(default,skip_serializing_if="Vec::is_empty")]
    pub audio_spans:Vec<AudioSpan>,
    pub atom_id: String,
    pub source_id: String,
    pub source_title: String,
    pub uri: String,
    pub kind: String,  // "video" | "photo"
    pub phase: String, // "then" | "now" | "interview"
    #[serde(default)]
    pub start_ms: u64,
    #[serde(default)]
    pub end_ms: u64,
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    #[serde(default = "default_half")]
    pub luma: f32,
    #[serde(default)]
    pub motion_energy: f32,
    #[serde(default)]
    pub shot_size: ShotSize,
    #[serde(default, alias = "has_speech")]
    pub has_lip_flap: bool,
    #[serde(default)]
    pub transcript: String,
    #[serde(default)]
    pub action_caption: String,
    #[serde(default)]
    pub phash: String,
    #[serde(default = "default_true")]
    pub clean: bool,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub embedding: Vec<f32>,
    #[serde(default)]
    pub thumb_path: String,
    #[serde(default = "default_one")]
    pub crop_zoom: f32,
    #[serde(default)]
    pub crop_offset_x: f32,
    #[serde(default)]
    pub crop_offset_y: f32,
    #[serde(default)]
    pub overlay_cropped_out: bool,
    #[serde(default)]
    pub has_corner_bug: bool,
    #[serde(default)]
    pub letterbox_ratio: f32,
    #[serde(default)]
    pub scene_id: String,
    #[serde(default)]
    pub characters: Vec<String>,
    #[serde(default)]
    pub dense_labels: Vec<String>,
    #[serde(default)]
    pub virtual_url: Option<String>,
    #[serde(default)]
    pub scene_card: Option<SceneCard>,
    #[serde(default)]
    pub filmstrip_path: String,
    #[serde(default = "default_neg60")]
    pub audio_db: f32,
    #[serde(default = "default_half")]
    pub focal_x: f32,
    #[serde(default = "default_half")]
    pub focal_y: f32,
    #[serde(default)]
    pub prev_atom_id: Option<String>,
    #[serde(default)]
    pub next_atom_id: Option<String>,
    #[serde(default)]
    pub event_arc_id: String,
    #[serde(default)]
    pub context_text: String,
    #[serde(default)]
    pub temporal_embedding: Vec<f32>,
    #[serde(default)]
    pub story_embedding: Vec<f32>,
    #[serde(default)]
    pub audio_tags: Vec<String>,
    #[serde(default)]
    pub ocr_text: String,
    #[serde(default)]
    pub motion_direction: String,
    #[serde(default)]
    pub has_burned_subs: bool,
    #[serde(default)]
    pub has_streamer_pip: bool,
    #[serde(default)]
    pub cam_vec: [f32; 3],
    #[serde(default = "default_center_xy")]
    pub eye_start: [f32; 2],
    #[serde(default = "default_center_xy")]
    pub eye_end: [f32; 2],
    #[serde(default)]
    pub gaze_dir: f32,
    #[serde(default)]
    pub action_curve: Vec<f32>,
    #[serde(default)]
    pub detected_objects: Vec<DetectedObject>,
    #[serde(default)]
    pub origin_packs: Vec<String>,
}

fn is_zero_ms(t:&u64)->bool{*t==0}
fn default_half() -> f32 { 0.5 }
fn default_one() -> f32 { 1.0 }
fn default_true() -> bool { true }
fn default_neg60() -> f32 { -60.0 }
fn default_center_xy() -> [f32; 2] { [0.5, 0.45] }

impl StoryNode {
    /// Hard requirements apply equally to beam search, refinements and locks.
    pub fn accepts_take(&self, a: &MediaAtom) -> bool {
        a.clean && !a.has_unremoved_overlay()
            && (self.direction.is_empty() || self.can_place(a))
            && !self.required_source_id.as_ref().is_some_and(|s| !s.is_empty() && s != &a.source_id)
            && !self.required_phase.as_ref().is_some_and(|s| !s.is_empty() && !a.phase.eq_ignore_ascii_case(s))
            && !self.required_scope.as_ref().is_some_and(|s| !s.is_empty() && !a.tags.contains(s))
            && !self.required_scene_id.as_ref().is_some_and(|s| !s.is_empty() && s != &a.scene_id)
            && !(self.media_mode == MediaMode::Film && a.is_photo())
            && !(self.media_mode == MediaMode::Photo && !a.is_photo())
            && !(self.media_mode == MediaMode::Interview && a.phase != "interview")
            && (self.tier != BeatTier::Quote || self.dialogue_window(a,0).is_ok())
    }

    pub fn accepts_auto_swap(&self, a: &MediaAtom) -> bool {
        self.pinned_atom_id.is_none() && self.tier != BeatTier::Quote
            && self.accepts_take(a) && self.cast_matches(a) && !self.spoken_conflict(a)
            && (a.is_photo() || a.duration_ms() >= (self.duration_ms() * 3).div_ceil(4))
    }
}

impl MediaAtom {
    pub fn duration_ms(&self) -> u64 {
        self.end_ms.saturating_sub(self.start_ms)
    }

    pub fn is_photo(&self) -> bool {
        self.kind == "photo"
    }

    /// Returns true if burned subtitles or a streamer PiP box exist and could NOT be
    /// cleanly cropped out via Smart Safe-Zoom + Directional Pan.
    pub fn has_unremoved_overlay(&self) -> bool {
        (self.has_burned_subs || self.has_streamer_pip) && !self.overlay_cropped_out
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VideoDigest {
    pub source_id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub channel: String,
    #[serde(default)]
    pub duration_s: f64,
    #[serde(default)]
    pub summary_transcript: String,
    #[serde(default)]
    pub is_remote: bool,
    #[serde(default)]
    pub source_url: String,
    #[serde(default)]
    pub dominant_emotion: String,
    #[serde(default)]
    pub dominant_color_mood: String,
    #[serde(default)]
    pub footage_type: String,
    #[serde(default)]
    pub scene_count: usize,
    #[serde(default)]
    pub atom_count: usize,
    #[serde(default)]
    pub key_topics: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VaultStore {
    pub topic: String,
    pub model_id: String,
    pub atoms: Vec<MediaAtom>,
    #[serde(default)]
    pub video_digests: HashMap<String, VideoDigest>,
}

impl VaultStore {
    pub fn load(path: &Path) -> Result<Self> {
        let raw = fs::read_to_string(path)
            .with_context(|| format!("Failed to read VaultStore: {}", path.display()))?;
        serde_json::from_str(raw.trim_start_matches('\u{feff}'))
            .with_context(|| format!("Invalid VaultStore JSON: {}", path.display()))
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(p) = path.parent() {
            fs::create_dir_all(p)?;
        }
        fs::write(path, serde_json::to_string_pretty(self)?)?;
        Ok(())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SourceEntry {
    /// Observations on the original source clock. Rebased when indexing.
    #[serde(default, skip_serializing_if="Vec::is_empty")]
    pub observations:Vec<VisualObservation>,
    pub id: String,
    pub title: String,
    pub path: String,
    #[serde(default = "default_then")]
    pub phase: String, // "then" | "now" | "interview"
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub context_text: String,
    #[serde(default)]
    pub source_url: String,
    #[serde(default)]
    pub origin_packs: Vec<String>,
    #[serde(default)]
    pub ephemeral: bool,
    #[serde(default)]
    pub page_url: String,
}

fn default_then() -> String { "then".to_string() }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceManifest {
    pub topic: String,
    pub sources: Vec<SourceEntry>,
}

impl SourceManifest {
    pub fn load(path: &Path) -> Result<Self> {
        let raw = fs::read_to_string(path)
            .with_context(|| format!("Failed to read SourceManifest: {}", path.display()))?;
        serde_json::from_str(raw.trim_start_matches('\u{feff}'))
            .with_context(|| format!("Invalid SourceManifest JSON: {}", path.display()))
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(p) = path.parent() {
            fs::create_dir_all(p)?;
        }
        fs::write(path, serde_json::to_string_pretty(self)?)?;
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CandidatePick {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<MatchWindow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visual_similarity: Option<f64>,
    pub atom_id: String,
    pub score: f64,
    pub reason: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpeedProfile {
    #[default]
    Normal,
    RampIn,
    ImpactSlowMo,
    FastMontage,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SolvedNode {
    pub node: StoryNode,
    pub chosen_atom_id: Option<String>,
    #[serde(default)]
    pub top_candidates: Vec<CandidatePick>,
    #[serde(default)]
    pub needs_refill: bool,
    #[serde(default)]
    pub refill_reason: String,
    #[serde(default)]
    pub speed_profile: SpeedProfile,
    #[serde(default)]
    pub best_in_offset_ms: u64,
}

impl SolvedNode {
    /// Timing decisions belong to the take they were made against.
    pub fn replace_take(&mut self, id: String, lock: bool) {
        if self.chosen_atom_id.as_deref() != Some(id.as_str()) {
            self.best_in_offset_ms = self.top_candidates.iter().find(|c| c.atom_id==id)
                .and_then(|c| c.window.as_ref()).map_or(0, |w| w.offset_ms);
            self.speed_profile = SpeedProfile::Normal;
            self.needs_refill = false;
            self.refill_reason.clear();
        }
        if lock {
            self.node.pinned_atom_id = Some(id.clone());
        }
        self.chosen_atom_id = Some(id);
    }
}

/// A plan is not a release ticket. Re-read project decisions at export.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StudioBinding {
    pub project_id: String,
    pub revision: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SolvedTimeline {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub studio: Option<StudioBinding>,
    /// A1 is the final program mix. Never add synthetic sounds to it.
    #[serde(default)]
    pub premixed: bool,
    #[serde(default)]
    pub timeline_mode: TimelineMode,
    #[serde(default, alias = "breathers")]
    pub breather_blocks: Vec<BreatherBlock>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub music_structure: Option<MusicStructureMap>,
    pub project_name: String,
    pub video_title: String,
    pub cartridge_name: String,
    #[serde(default)]
    pub voice_path: String,
    #[serde(default)]
    pub srt_path: String,
    #[serde(default)]
    pub bgm_path: String,
    #[serde(default)]
    pub bgm_by_mood: HashMap<String, String>,
    #[serde(default = "default_watermark")]
    pub watermark_label: String,
    #[serde(default)]
    pub aspect_ratio: String,
    pub nodes: Vec<SolvedNode>,
}

impl SolvedTimeline {
    pub fn load(path: &Path) -> Result<Self> {
        let raw = fs::read_to_string(path)
            .with_context(|| format!("Failed to read SolvedTimeline: {}", path.display()))?;
        serde_json::from_str(raw.trim_start_matches('\u{feff}'))
            .with_context(|| format!("Invalid SolvedTimeline JSON: {}", path.display()))
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(p) = path.parent() {
            fs::create_dir_all(p)?;
        }
        fs::write(path, serde_json::to_string_pretty(self)?)?;
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CartridgeSpec {
    pub name: String,
    #[serde(default = "default_narration_media")]
    pub narration_media: MediaMode,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_min_width")]
    pub min_width: u32,
    #[serde(default = "default_min_clip_ms")]
    pub min_clip_ms: u64,
    #[serde(default = "default_max_clip_ms")]
    pub max_clip_ms: u64,
    #[serde(default = "default_hero_max_clip_ms")]
    pub hero_max_clip_ms: u64,
    #[serde(default = "default_true")]
    pub forbid_lip_flap_on_broll: bool,
    #[serde(default)]
    pub chronological_weight: f64,
    #[serde(default = "default_sem_w")]
    pub semantic_weight: f64,
    #[serde(default = "default_tr_w")]
    pub transcript_weight: f64,
    #[serde(default = "default_mot_w")]
    pub motion_match_weight: f64,
    #[serde(default = "default_shot_pen")]
    pub shot_variety_penalty: f64,
    #[serde(default = "default_luma_pen")]
    pub luma_jump_penalty: f64,
    #[serde(default = "default_src_pen")]
    pub same_source_penalty: f64,
    #[serde(default = "default_true")]
    pub dissolve_on_section: bool,
    #[serde(default = "default_true")]
    pub dissolve_on_photo_shift: bool,
    #[serde(default)]
    pub dissolve_all: bool,
    #[serde(default = "default_dissolve_ms")]
    pub dissolve_ms: u64,
    #[serde(default = "default_true")]
    pub show_section_titles: bool,
    #[serde(default = "default_true")]
    pub show_lower_thirds: bool,
    #[serde(default = "default_grain")]
    pub grain_opacity: f64,
    #[serde(default = "default_vig")]
    pub vignette_opacity: f64,
    #[serde(default = "default_bgm")]
    pub bgm_volume: f64,
    #[serde(default = "default_quote")]
    pub quote_volume: f64,
    #[serde(default = "default_wm")]
    pub watermark_opacity: f64,
    #[serde(default)]
    pub max_continuous_source_ms: u64,
    #[serde(default)]
    pub max_original_audio_ms: u64,
    #[serde(default)]
    pub enable_macro_pacing: bool,
}

fn default_narration_media() -> MediaMode { MediaMode::Film }
fn default_min_width() -> u32 { 426 }
fn default_min_clip_ms() -> u64 { 1800 }
fn default_max_clip_ms() -> u64 { 4500 }
fn default_hero_max_clip_ms() -> u64 { 6500 }
fn default_sem_w() -> f64 { 30.0 }
fn default_tr_w() -> f64 { 1.5 }
fn default_mot_w() -> f64 { 4.0 }
fn default_shot_pen() -> f64 { 2.5 }
fn default_luma_pen() -> f64 { 2.0 }
fn default_src_pen() -> f64 { 2.2 }
fn default_dissolve_ms() -> u64 { 450 }
fn default_grain() -> f64 { 0.25 }
fn default_vig() -> f64 { 0.85 }
fn default_bgm() -> f64 { 0.14 }
fn default_quote() -> f64 { 0.92 }
fn default_wm() -> f64 { 0.35 }

impl CartridgeSpec {
    pub fn load(path: &Path) -> Result<Self> {
        let raw = fs::read_to_string(path)
            .with_context(|| format!("Failed to read CartridgeSpec: {}", path.display()))?;
        toml::from_str(&raw)
            .with_context(|| format!("Invalid CartridgeSpec TOML: {}", path.display()))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuoteHighlight {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
    #[serde(default)]
    pub speaker: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FilmScene {
    pub scene_id: String,
    pub source_id: String,
    pub start_ms: u64,
    pub end_ms: u64,
    #[serde(default)]
    pub location_hint: String,
    #[serde(default)]
    pub characters: Vec<String>,
    #[serde(default)]
    pub srt_dialogue: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub emotional_tone: String,
    #[serde(default)]
    pub quote_highlights: Vec<QuoteHighlight>,
    #[serde(default)]
    pub atom_ids: Vec<String>,
    #[serde(default)]
    pub keyframe_sheet_path: String,
    #[serde(default)]
    pub color_mood: String,
    #[serde(default)]
    pub composition_summary: String,
    #[serde(default)]
    pub footage_type: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FilmStoryBible {
    pub film_title: String,
    #[serde(default)]
    pub source_path: String,
    #[serde(default)]
    pub srt_path: String,
    #[serde(default)]
    pub total_duration_ms: u64,
    #[serde(default)]
    pub character_map: std::collections::HashMap<String, String>,
    #[serde(default)]
    pub scenes: Vec<FilmScene>,
    #[serde(default)]
    pub video_digests: std::collections::HashMap<String, VideoDigest>,
}

impl FilmStoryBible {
    pub fn load(path: &Path) -> Result<Self> {
        let raw = fs::read_to_string(path)
            .with_context(|| format!("Failed to read FilmStoryBible: {}", path.display()))?;
        serde_json::from_str(raw.trim_start_matches('\u{feff}'))
            .with_context(|| format!("Invalid FilmStoryBible JSON: {}", path.display()))
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(p) = path.parent() {
            fs::create_dir_all(p)?;
        }
        fs::write(path, serde_json::to_string_pretty(self)?)?;
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StylePluginSpec {
    pub name: String,
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_cartridge_rel")]
    pub cartridge_path: String,
    #[serde(default = "default_rules_rel")]
    pub director_rules_path: String,
    #[serde(default)]
    pub quote_break_enabled: bool,
    #[serde(default = "default_true")]
    pub default_story_lock: bool,
}

fn default_cartridge_rel() -> String { "cartridge.toml".to_string() }
fn default_rules_rel() -> String { "director_rules.md".to_string() }

impl StylePluginSpec {
    pub fn load(path: &Path) -> Result<Self> {
        let raw = fs::read_to_string(path)
            .with_context(|| format!("Failed to read StylePluginSpec: {}", path.display()))?;
        toml::from_str(&raw)
            .with_context(|| format!("Invalid StylePluginSpec TOML: {}", path.display()))
    }
}

pub fn load_style_plugin(plugins_dir: &Path, name: &str) -> Result<(StylePluginSpec, CartridgeSpec, String)> {
    let plugins_dir=bundled_plugins(plugins_dir);
    let pdir = plugins_dir.join(name);
    let spec = StylePluginSpec::load(&pdir.join("plugin.toml"))?;
    let cpath = pdir.join(&spec.cartridge_path);
    let cartridge = CartridgeSpec::load(&cpath)?;
    let rpath = pdir.join(&spec.director_rules_path);
    let rules = if rpath.is_file() {
        fs::read_to_string(&rpath).unwrap_or_default()
    } else {
        String::new()
    };
    Ok((spec, cartridge, rules))
}

fn bundled_plugins(dir:&Path)->std::path::PathBuf {
    if dir==Path::new("plugins") && !dir.is_dir(){install_root().join(dir)}else{dir.to_path_buf()}
}

pub fn list_style_plugins(plugins_dir: &Path) -> Result<Vec<StylePluginSpec>> {
    let plugins_dir = bundled_plugins(plugins_dir);
    let mut out = Vec::new();
    if !plugins_dir.is_dir() {
        return Ok(out);
    }
    let mut entries: Vec<_> = fs::read_dir(plugins_dir)?.filter_map(|e| e.ok()).collect();
    entries.sort_by_key(|e| e.file_name());
    for ent in entries {
        let pt = ent.path().join("plugin.toml");
        if pt.is_file() {
            if let Ok(sp) = StylePluginSpec::load(&pt) {
                out.push(sp);
            }
        }
    }
    Ok(out)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VirtualMediaItem {
    pub virtual_id: String,
    pub channel: String,
    pub kind: String,
    pub title: String,
    pub virtual_url: String,
    #[serde(default)]
    pub thumb_url: String,
    #[serde(default)]
    pub duration_s: f64,
    #[serde(default)]
    pub transcript_excerpt: String,
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VirtualMediaIndex {
    pub query: String,
    #[serde(default)]
    pub items: Vec<VirtualMediaItem>,
}

impl VirtualMediaIndex {
    pub fn load(path: &Path) -> Result<Self> {
        let raw = fs::read_to_string(path)
            .with_context(|| format!("Failed to read VirtualMediaIndex: {}", path.display()))?;
        serde_json::from_str(raw.trim_start_matches('\u{feff}'))
            .with_context(|| format!("Invalid VirtualMediaIndex JSON: {}", path.display()))
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(p) = path.parent() {
            fs::create_dir_all(p)?;
        }
        fs::write(path, serde_json::to_string_pretty(self)?)?;
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MaterializePick {
    pub virtual_id: String,
    #[serde(default)]
    pub start_s: f64,
    #[serde(default = "default_slice_s")]
    pub duration_s: f64,
    #[serde(default)]
    pub scope: String,
    #[serde(default = "default_then")]
    pub phase: String,
    #[serde(default)]
    pub cue: String,
}

fn default_slice_s() -> f64 { 12.0 }

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn style_plugin_and_bible_roundtrip() {
        let uniq = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("cinecore_ir_test_{uniq}"));
        let pdir = root.join("phephim_recap");
        fs::create_dir_all(&pdir).unwrap();
        fs::write(
            pdir.join("plugin.toml"),
            r#"
name = "phephim_recap"
display_name = "Phe Phim Narrative Recap"
description = "Story-locked recap"
quote_break_enabled = true
default_story_lock = true
"#,
        )
        .unwrap();
        fs::write(
            pdir.join("cartridge.toml"),
            "name = \"phephim_recap\"\nsemantic_weight = 90.0\n",
        )
        .unwrap();
        fs::write(pdir.join("director_rules.md"), "# Rules\nStay in scene.").unwrap();

        let listed = list_style_plugins(&root).unwrap();
        assert_eq!(listed.len(), 1);
        let (sp, cart, rules) = load_style_plugin(&root, "phephim_recap").unwrap();
        assert!(sp.quote_break_enabled);
        assert_eq!(cart.name, "phephim_recap");
        assert!(rules.contains("Stay in scene"));

        let bible_path = root.join("bible.json");
        let mut cmap = std::collections::HashMap::new();
        cmap.insert("CHAR_01".into(), "Pan Sheng".into());
        let bible = FilmStoryBible {
            film_title: "No More Bets".into(),
            source_path: "movie.mp4".into(),
            srt_path: "movie.srt".into(),
            total_duration_ms: 600_000,
            character_map: cmap,
            scenes: vec![FilmScene {
                scene_id: "scene_001".into(),
                source_id: "nmb_part01".into(),
                start_ms: 15_000,
                end_ms: 55_000,
                location_hint: "Office".into(),
                characters: vec!["Pan Sheng".into()],
                srt_dialogue: "Hello".into(),
                summary: "Pan Sheng at work".into(),
                emotional_tone: "reflective".into(),
                quote_highlights: vec![],
                atom_ids: vec!["nmb_part01_s001".into()],
                keyframe_sheet_path: String::new(),
                ..Default::default()
            }],
            ..Default::default()
        };
        bible.save(&bible_path).unwrap();
        let loaded = FilmStoryBible::load(&bible_path).unwrap();
        assert_eq!(loaded.scenes.len(), 1);
        assert_eq!(loaded.character_map.get("CHAR_01").map(String::as_str), Some("Pan Sheng"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn backwards_compat_ir_defaults() {
        let legacy_node_json = r#"{
            "id": 1,
            "start_ms": 0,
            "end_ms": 2500,
            "narration": "Legacy narration line"
        }"#;
        let node: StoryNode = serde_json::from_str(legacy_node_json).unwrap();
        assert_eq!(node.pre_pause_ms, 0);
        assert_eq!(node.post_pause_ms, 0);

        let legacy_atom_json = r#"{
            "atom_id": "a1",
            "source_id": "s1",
            "source_title": "Legacy",
            "uri": "clip.mp4",
            "kind": "video",
            "phase": "then"
        }"#;
        let atom: MediaAtom = serde_json::from_str(legacy_atom_json).unwrap();
        assert!(atom.audio_tags.is_empty());
        assert!(atom.ocr_text.is_empty());
        assert!(atom.motion_direction.is_empty());
        assert_eq!(atom.crop_offset_x, 0.0);
        assert_eq!(atom.crop_offset_y, 0.0);
        assert!(!atom.overlay_cropped_out);

        let legacy_cart: CartridgeSpec = toml::from_str("name = \"legacy\"").unwrap();
        assert_eq!(legacy_cart.min_width, 426);
    }

    #[test]
    fn accepts_take_allows_cleanly_cropped_overlays_only() {
        let node = StoryNode {
            id: 1,
            start_ms: 0,
            end_ms: 3000,
            ..Default::default()
        };
        let mut atom = MediaAtom {
            atom_id: "a1".into(),
            clean: true,
            has_burned_subs: true,
            overlay_cropped_out: false,
            ..Default::default()
        };
        assert!(!node.accepts_take(&atom));
        atom.overlay_cropped_out = true;
        atom.crop_zoom = 1.48;
        assert!(node.accepts_take(&atom));

        atom.has_burned_subs = false;
        atom.has_streamer_pip = true;
        atom.overlay_cropped_out = false;
        assert!(!node.accepts_take(&atom));
        atom.overlay_cropped_out = true;
        assert!(node.accepts_take(&atom));
    }
}

/// Resolve the project interpreter before falling back to the process PATH.
/// Resolve bundled resources from an installed bin/ or a Cargo target/ tree.
/// User-supplied project and output paths keep their original working directory.
pub fn install_root() -> std::path::PathBuf {
    if let Some(dir)=std::env::var_os("CINECORE_HOME").filter(|v|!v.is_empty()){
        return dir.into();
    }
    if let Ok(exe)=std::env::current_exe() {
        for dir in exe.ancestors().skip(1).take(5) {
            if dir.join("workers/deep_analyze.py").is_file() && dir.join("mcp/cinecore-mcp.mjs").is_file() {
                return dir.to_path_buf();
            }
        }
    }
    ".".into()
}

pub fn workers_dir() -> std::path::PathBuf {
    std::env::var_os("CINECORE_WORKERS_DIR").filter(|x|!x.is_empty())
        .map(Into::into).unwrap_or_else(||install_root().join("workers"))
}

pub fn default_python() -> std::path::PathBuf {
    let root = install_root();
    for env in [".studio-venv", ".venv"] {
        let local = root.join(env).join(if cfg!(windows) { "Scripts/python.exe" } else { "bin/python" });
        if local.is_file() {
            return local;
        }
    }
    std::path::PathBuf::from(if cfg!(windows) { "python" } else { "python3" })
}

pub fn cache_root() -> std::path::PathBuf {
    std::env::var_os("CINECORE_CACHE_ROOT").filter(|x| !x.is_empty())
        .map(std::path::PathBuf::from).unwrap_or_else(|| "global_cache".into())
}
