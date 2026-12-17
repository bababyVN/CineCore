//! JSON contract shared with workers/music_index.py. All offsets are milliseconds.
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, path::Path};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimelineMode {
    #[default]
    Voiceover,
    DialogueMontage,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SearchQuery {
    Legacy(String),
    Detailed {
        q: String,
        kind: String,
        #[serde(default)]
        entity: String,
        #[serde(default)]
        era: String,
    },
}

impl std::ops::Deref for SearchQuery {
    type Target = str;
    fn deref(&self) -> &str {
        match self {
            Self::Legacy(q) | Self::Detailed { q, .. } => q,
        }
    }
}
impl From<&str> for SearchQuery {
    fn from(q: &str) -> Self {
        Self::Legacy(q.to_owned())
    }
}
impl From<String> for SearchQuery {
    fn from(q: String) -> Self {
        Self::Legacy(q)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Energy {
    Low,
    Rolling,
    HardStop,
    Climax,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Interval {
    pub start_ms: u64,
    pub end_ms: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BreatherBlock {
    pub start_ms: u64,
    pub end_ms: u64,
    #[serde(default)]
    pub reason: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EnergyPhase {
    pub start_ms: u64,
    pub end_ms: u64,
    pub level: Energy,
    pub target_shot_ms: [u64; 2],
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MusicStructureMap {
    pub track_id: String,
    pub path: String,
    pub mood: String,
    pub bpm: f32,
    pub is_rhythmic: bool,
    pub duration_ms: u64,
    pub drop_ms: Option<u64>,
    pub phrases_ms: Vec<u64>,
    pub beats_ms: Vec<u64>,
    pub downbeats_ms: Vec<u64>,
    pub rolls: Vec<Interval>,
    pub hard_stops: Vec<Interval>,
    pub energy_step_ms: u64,
    pub energy_curve: Vec<f32>,
    pub energy_phases: Vec<EnergyPhase>,
    pub stems: HashMap<String, String>,
}

impl MusicStructureMap {
    pub fn load(path: &Path) -> Result<Self> {
        let raw = std::fs::read_to_string(path).with_context(|| path.display().to_string())?;
        let map: Self = serde_json::from_str(raw.trim_start_matches('\u{feff}'))?;
        map.validate()?;
        Ok(map)
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.duration_ms > 0 && !self.energy_phases.is_empty(),
            "Empty audiomap"
        );
        ensure!(
            self.drop_ms.is_none_or(|t| t < self.duration_ms),
            "Drop outside track"
        );
        ensure!(
            self.energy_curve.iter().all(|x| (0.0..=1.0).contains(x)),
            "Invalid energy"
        );
        for list in [&self.phrases_ms, &self.beats_ms, &self.downbeats_ms] {
            ensure!(
                list.is_sorted() && list.last().is_none_or(|x| *x <= self.duration_ms),
                "Invalid music markers"
            );
        }
        for list in [&self.hard_stops, &self.rolls] {
            let mut prev = 0;
            for x in list {
                ensure!(
                    prev <= x.start_ms && x.start_ms < x.end_ms && x.end_ms <= self.duration_ms,
                    "Invalid music interval"
                );
                prev = x.end_ms;
            }
        }
        let mut prev = 0;
        for p in &self.energy_phases {
            let [min, max] = p.target_shot_ms;
            ensure!(
                prev <= p.start_ms && p.start_ms < p.end_ms && p.end_ms <= self.duration_ms,
                "Unsorted, overlapping or out-of-range energy phase"
            );
            ensure!(
                0 < min && min <= max && max <= self.duration_ms.max(7500),
                "Invalid shot length"
            );
            prev = p.end_ms;
        }
        Ok(())
    }

    pub fn at(&self, ms: u64) -> Option<&EnergyPhase> {
        self.energy_phases
            .iter()
            .find(|p| p.start_ms <= ms && ms < p.end_ms)
    }
    pub fn tail_after(&self, ms: u64) -> bool {
        self.hard_stops
            .iter()
            .map(|s| s.start_ms)
            .chain(self.drop_ms)
            .chain(
                self.energy_phases
                    .iter()
                    .filter(|p| p.level == Energy::Climax)
                    .map(|p| p.start_ms),
            )
            .any(|t| t >= ms && t - ms <= 1500)
    }
}
