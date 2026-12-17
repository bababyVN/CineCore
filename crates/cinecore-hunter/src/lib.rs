pub mod cdp_sniffer;
pub mod entities;
pub mod firewall;
pub mod net;
pub mod providers;
pub mod ram_probe;
pub mod smart_seek;
pub mod sniffer;
pub mod sniper;

use anyhow::Result;
use cinecore_ir::{DirectorBlueprint, SolvedTimeline, SourceEntry, SourceManifest};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::thread;
use std::time::Duration;

pub use cdp_sniffer::{cdp_sniff_page_media, is_ephemeral_signed_url, CdpMediaHit};
pub use entities::{
    append_safe_negatives, build_query_bundle_for_node, build_query_bundle_from_raw,
    norm_query_key, plan_concept_packs_from_blueprint, plan_queries_from_blueprint,
    plan_queries_from_blueprint_with_history,
};
pub use firewall::{
    is_blocked_page_domain, is_clean_media_url, is_direct_video_url, score_candidate,
    verify_downloaded_media,
};
pub use net::{
    cookie_jar_get, cookie_jar_put, load_env_map, query_cache_get, query_cache_put,
    run_command_with_timeout, stable_id, url_cache_get, url_cache_put, DEFAULT_QUERY_CACHE_TTL_SECS,
    DEFAULT_URL_CACHE_TTL_SECS,
};
pub use ram_probe::{
    compute_resolution_penalty, filter_ram_frames_with_gpu, parse_m3u8_manifest,
    passes_relaxed_physics_gate, probe_stream_metadata_in_ram, probe_url_in_ram,
    sample_keyframes_rgb384_in_ram, RamFilterVerdict, RamProbeConfig, RamProbeResult,
};
pub use sniffer::{parse_html_evidence, sniff_webpage};
pub use sniper::{
    append_ytdlp_auth_args, build_virtual_internet_atoms, build_virtual_remote_video_atoms,
    build_virtual_youtube_atoms, download_youtube_source_native, encode_stream5_spec,
    encode_stream_spec, fetch_youtube_entry_metadata, inspect_clip_filmstrip, is_youtube_query_or_url,
    plan_remote_sample_windows, resolve_remote_stream_for_scdet, scout_youtube_storyboard,
    sniper_download_clip, trim_local_clip_fast, InspectClipReport, StoryboardScoutResult,
    TranscriptLine,
};
pub use smart_seek::{
    find_best_youtube_window_s, load_article_index_candidates, pick_best_window_from_metadata,
    select_direct_stream_offset_s, verify_candidate_in_ram, verify_face_if_gallery_exists,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaCandidate {
    pub candidate_id: String,
    pub query: String,
    #[serde(default)]
    pub scope: String,
    #[serde(default)]
    pub phase: String,
    pub provider: String,
    #[serde(default)]
    pub domain: String,
    pub kind: String, // "photo" | "video"
    pub title: String,
    pub media_url: String,
    #[serde(default)]
    pub page_url: String,
    #[serde(default)]
    pub thumb_url: String,
    #[serde(default)]
    pub snippet: String,
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    #[serde(default)]
    pub duration_s: f64,
    #[serde(default)]
    pub relevance_score: f64,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub origin_packs: Vec<String>,
    #[serde(default)]
    pub ephemeral: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArticleEvidence {
    pub url: String,
    #[serde(default)]
    pub domain: String,
    #[serde(default)]
    pub headline: String,
    #[serde(default)]
    pub published_date: String,
    #[serde(default)]
    pub snippet: String,
    #[serde(default)]
    pub lead_image_url: String,
    #[serde(default)]
    pub extra_images: Vec<String>,
    #[serde(default)]
    pub video_urls: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EntityQuery {
    #[serde(default)]
    pub selection: smart_seek::Selection,
    pub query: String,
    #[serde(default)]
    pub scope: String,
    #[serde(default)]
    pub phase: String,
    #[serde(default)]
    pub desired_kind: String, // "photo" | "video" | "any"
    #[serde(default)]
    pub beat_ids: Vec<usize>,
    #[serde(default)]
    pub entity_query: String,
    #[serde(default)]
    pub visual_query: String,
    #[serde(default)]
    pub atmosphere_query: String,
    #[serde(default)]
    pub news_query: String,
    #[serde(default)]
    pub native_query: String,
    #[serde(default)]
    pub angle: String,
    #[serde(default)]
    pub allow_memes: bool,
}

impl EntityQuery {
    pub fn effective_entity_query(&self) -> &str {
        if !self.entity_query.trim().is_empty() {
            self.entity_query.trim()
        } else {
            self.query.trim()
        }
    }

    pub fn effective_visual_query(&self) -> &str {
        if !self.visual_query.trim().is_empty() {
            self.visual_query.trim()
        } else {
            self.query.trim()
        }
    }

    pub fn effective_stock_query(&self) -> &str {
        if !self.atmosphere_query.trim().is_empty() {
            self.atmosphere_query.trim()
        } else {
            self.effective_visual_query()
        }
    }

    pub fn effective_news_query(&self) -> &str {
        if !self.news_query.trim().is_empty() {
            self.news_query.trim()
        } else {
            self.query.trim()
        }
    }

    pub fn effective_youtube_query(&self) -> String {
        append_safe_negatives(self.effective_visual_query(), true)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UniversalHuntIndex {
    pub mode: String, // "zero_key" | "hybrid_with_optional_keys"
    #[serde(default)]
    pub active_providers: Vec<String>,
    #[serde(default)]
    pub queries: Vec<EntityQuery>,
    #[serde(default)]
    pub evidences: Vec<ArticleEvidence>,
    #[serde(default)]
    pub candidates: Vec<MediaCandidate>,
}

impl UniversalHuntIndex {
    pub fn load(path: &Path) -> Result<Self> {
        let raw = fs::read_to_string(path)?;
        Ok(serde_json::from_str(raw.trim_start_matches('\u{feff}'))?)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(p) = path.parent() {
            fs::create_dir_all(p)?;
        }
        fs::write(path, serde_json::to_string_pretty(self)?)?;
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct HunterConfig {
    pub limit_per_provider: usize,
    pub enable_sniff: bool,
    pub enable_youtube_meta: bool,
    pub cluster_beats: bool,
    pub gap_fill_mode: bool,
    pub use_cache: bool,
}

impl Default for HunterConfig {
    fn default() -> Self {
        Self {
            limit_per_provider: 6,
            enable_sniff: true,
            enable_youtube_meta: true,
            cluster_beats: true,
            gap_fill_mode: false,
            use_cache: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MaterializeReport {
    pub added_photos: usize,
    pub added_videos: usize,
    pub rejected_quality: usize,
    pub skipped_duplicates: usize,
}

/// Fan out 3-Tier Waterfall providers in parallel threads with Query Cache & Provider-Aware Routing.
pub fn hunt_entity_query(eq: &EntityQuery, cfg: &HunterConfig) -> Result<UniversalHuntIndex> {
    let cache_key = format!(
        "v2|{}|yt={}|gap={}|limit={}|sniff={}",
        serde_json::to_string(eq)?, cfg.enable_youtube_meta, cfg.gap_fill_mode,cfg.limit_per_provider,cfg.enable_sniff
    );
    if cfg.use_cache {
        if let Some(cached) =
            net::query_cache_get::<UniversalHuntIndex>("hunt_entity_v61", &cache_key, net::DEFAULT_QUERY_CACHE_TTL_SECS)
        {
            return Ok(cached);
        }
    }

    let env_map = load_env_map();
    let lim = cfg.limit_per_provider.clamp(1, 10);

    let scope = eq.scope.as_str();
    let phase = eq.phase.as_str();
    let q_entity = eq.effective_entity_query();
    let q_visual = eq.effective_visual_query();
    let q_stock = eq.effective_stock_query();
    let q_news = eq.effective_news_query();
    let q_yt = eq.effective_youtube_query();
    let q_native = eq.native_query.trim();
    let run_native_wave = !q_native.is_empty()
        && !q_native.eq_ignore_ascii_case(q_news)
        && !q_native.eq_ignore_ascii_case(q_visual);

    let mut active = vec![
        "wikipedia".to_string(),
        "wikimedia".to_string(),
        "openverse".to_string(),
        "tvmaze".to_string(),
        "archive_org".to_string(),
        "nasa_media".to_string(),
        "wikimedia_video".to_string(),
        "mixkit_video".to_string(),
    ];
    if cfg.enable_youtube_meta {
        active.push("youtube_meta".to_string());
    }
    if run_native_wave {
        active.push("bilingual_native_wave".to_string());
    }

    let tmdb_key = env_map.get("TMDB_API_KEY").cloned();
    let pexels_key = env_map.get("PEXELS_API_KEY").cloned();
    let pixabay_key = env_map.get("PIXABAY_API_KEY").cloned();
    let tenor_key = env_map.get("TENOR_API_KEY").cloned();
    let brave_key = env_map.get("BRAVE_API_KEY").cloned();
    let searx_url = env_map.get("SEARXNG_URL").cloned();
    let yt_key = env_map.get("YOUTUBE_API_KEY").cloned();

    let has_optional = tmdb_key.is_some()
        || pexels_key.is_some()
        || pixabay_key.is_some()
        || (eq.allow_memes && tenor_key.is_some())
        || brave_key.is_some()
        || searx_url.is_some()
        || yt_key.is_some();

    if tmdb_key.is_some() {
        active.push("tmdb".into());
    }
    if pexels_key.is_some() {
        active.push("pexels".into());
    }
    if pixabay_key.is_some() {
        active.push("pixabay_video".into());
    }
    if eq.allow_memes && tenor_key.is_some() {
        active.push("tenor_meme".into());
    }
    if brave_key.is_some() {
        active.push("brave_images".into());
    }
    if searx_url.is_some() {
        active.push("searxng".into());
    }
    if yt_key.is_some() {
        active.push("youtube_api".into());
    }

    // Tier 1 (Structured APIs & Open Archives) + Tier 2 (YouTube Meta/API)
    let (mut evs, mut raw_cands) = thread::scope(|s| {
        let h_wp = s.spawn(|| providers::query_wikipedia(q_entity, scope, phase, lim));
        let h_wm = s.spawn(|| providers::query_wikimedia(q_entity, scope, phase, lim));
        let h_tv = s.spawn(|| providers::query_tvmaze(q_entity, scope, phase, lim));
        let h_tmdb = tmdb_key
            .as_deref()
            .map(|k| s.spawn(move || providers::query_tmdb(q_entity, scope, phase, k, lim)));

        let h_ov = s.spawn(|| providers::query_openverse(q_stock, scope, phase, lim));
        let h_px = pexels_key
            .as_deref()
            .map(|k| s.spawn(move || providers::query_pexels(q_stock, scope, phase, k, lim)));
        let h_pxb = pixabay_key
            .as_deref()
            .map(|k| s.spawn(move || providers::query_pixabay_videos(q_stock, scope, phase, k, lim)));

        let h_ia = s.spawn(|| providers::query_archive_org(q_visual, scope, phase, 3));
        let h_nasa = s.spawn(|| providers::query_nasa_media(q_visual, scope, phase, 3));
        let h_wmv = s.spawn(|| providers::query_wikimedia_videos(q_visual, scope, phase, 3));
        let h_mx = s.spawn(|| providers::query_mixkit_videos(q_stock, scope, phase, 4));

        let h_br = brave_key
            .as_deref()
            .map(|k| s.spawn(move || providers::query_brave(q_news, scope, phase, k, lim)));
        let h_sx = searx_url
            .as_deref()
            .map(|u| s.spawn(move || providers::query_searxng(q_news, scope, phase, u, lim)));

        let q_yt_ref = q_yt.as_str();
        let h_ytm = if cfg.enable_youtube_meta {
            Some(s.spawn(move || providers::query_youtube_meta(q_yt_ref, scope, phase, 4)))
        } else {
            None
        };
        let h_yta = yt_key
            .as_deref()
            .map(|k| s.spawn(move || providers::query_youtube_api(q_yt_ref, scope, phase, k, 4)));

        let h_tnr = if eq.allow_memes {
            tenor_key
                .as_deref()
                .map(|k| s.spawn(move || providers::query_tenor_memes(q_visual, scope, phase, k, lim)))
        } else {
            None
        };
        let h_nat_ytm = if run_native_wave && cfg.enable_youtube_meta {
            Some(s.spawn(|| providers::query_youtube_meta(q_native, scope, phase, 3)))
        } else {
            None
        };

        let mut all_cands = Vec::new();
        let all_evs = Vec::new();

        if let Ok(v) = h_wp.join() { all_cands.extend(v); }
        if let Ok(v) = h_wm.join() { all_cands.extend(v); }
        if let Ok(v) = h_ov.join() { all_cands.extend(v); }
        if let Ok(v) = h_tv.join() { all_cands.extend(v); }
        if let Ok(v) = h_ia.join() { all_cands.extend(v); }
        if let Ok(v) = h_nasa.join() { all_cands.extend(v); }
        if let Ok(v) = h_wmv.join() { all_cands.extend(v); }
        if let Ok(v) = h_mx.join() { all_cands.extend(v); }
        if let Some(h) = h_ytm { if let Ok(v) = h.join() { all_cands.extend(v); } }
        if let Some(h) = h_tmdb { if let Ok(v) = h.join() { all_cands.extend(v); } }
        if let Some(h) = h_px { if let Ok(v) = h.join() { all_cands.extend(v); } }
        if let Some(h) = h_pxb { if let Ok(v) = h.join() { all_cands.extend(v); } }
        if let Some(h) = h_tnr { if let Ok(v) = h.join() { all_cands.extend(v); } }
        if let Some(h) = h_br { if let Ok(v) = h.join() { all_cands.extend(v); } }
        if let Some(h) = h_sx { if let Ok(v) = h.join() { all_cands.extend(v); } }
        if let Some(h) = h_yta { if let Ok(v) = h.join() { all_cands.extend(v); } }
        if let Some(h) = h_nat_ytm { if let Ok(v) = h.join() { all_cands.extend(v); } }

        (all_evs, all_cands)
    });

    // Tier 3 (HTML Sniffer / DDG Lite / Bing News RSS) ONLY when gap_fill_mode is enabled OR Tier 1+2 < 2 clean hits
    let tier12_clean_count = raw_cands
        .iter()
        .filter(|c| is_clean_media_url(&c.media_url))
        .count();
    if cfg.gap_fill_mode || tier12_clean_count < 2 {
        active.push("ddg_lite".to_string());
        active.push("bing_news_rss".to_string());
        let (t3_evs, t3_cands) = thread::scope(|s| {
            let h_ddg = s.spawn(|| providers::query_ddg_lite_and_sniff(q_news, scope, phase, 4, cfg.enable_sniff));
            let h_rss = s.spawn(|| providers::query_bing_news_rss_and_sniff(q_news, scope, phase, 4, cfg.enable_sniff));
            let h_nat_rss = if run_native_wave {
                Some(s.spawn(|| providers::query_bing_news_rss_and_sniff(q_native, scope, phase, 3, cfg.enable_sniff)))
            } else {
                None
            };
            let h_nat_ddg = if run_native_wave {
                Some(s.spawn(|| providers::query_ddg_lite_and_sniff(q_native, scope, phase, 3, cfg.enable_sniff)))
            } else {
                None
            };

            let mut t3_c = Vec::new();
            let mut t3_e = Vec::new();
            if let Ok((e, c)) = h_ddg.join() { t3_e.extend(e); t3_c.extend(c); }
            if let Ok((e, c)) = h_rss.join() { t3_e.extend(e); t3_c.extend(c); }
            if let Some(h) = h_nat_rss {
                if let Ok((e, c)) = h.join() { t3_e.extend(e); t3_c.extend(c); }
            }
            if let Some(h) = h_nat_ddg {
                if let Ok((e, c)) = h.join() { t3_e.extend(e); t3_c.extend(c); }
            }
            (t3_e, t3_c)
        });
        evs.extend(t3_evs);
        raw_cands.extend(t3_cands);

        // Tier 3b: Chrome CDP Network Interception fallback when gap-fill needs video/JS assets
        let clean_videos = raw_cands
            .iter()
            .filter(|c| c.kind == "video" && is_clean_media_url(&c.media_url))
            .count();
        if cfg.gap_fill_mode && cfg.enable_sniff && clean_videos < 2 && !evs.is_empty() {
            active.push("cdp_network_sniffer".to_string());
            let mut sniffed_pages = 0usize;
            for ev in &evs {
                if sniffed_pages >= 2 || ev.url.is_empty() {
                    continue;
                }
                if net::url_cache_get(&ev.url, DEFAULT_URL_CACHE_TTL_SECS).is_some() {
                    continue;
                }
                sniffed_pages += 1;
                if let Ok(hits) = cdp_sniff_page_media(&ev.url, 8) {
                    let _ = net::url_cache_put(&ev.url, &hits.len().to_string());
                    for hit in hits.into_iter().take(4) {
                        let sc = score_candidate(
                            &eq.query,
                            &ev.headline,
                            &ev.snippet,
                            &hit.media_url,
                            "cdp_sniffer",
                            0,
                            0,
                            &eq.phase,
                        );
                        raw_cands.push(MediaCandidate {
                            candidate_id: stable_id("cdp", &hit.media_url),
                            query: eq.query.clone(),
                            scope: eq.scope.clone(),
                            phase: eq.phase.clone(),
                            provider: "cdp_sniffer".to_string(),
                            domain: net::extract_domain(&hit.page_url),
                            kind: hit.kind,
                            title: ev.headline.clone(),
                            media_url: hit.media_url.clone(),
                            page_url: hit.page_url,
                            thumb_url: hit.media_url,
                            snippet: ev.snippet.clone(),
                            width: 0,
                            height: 0,
                            duration_s: 0.0,
                            relevance_score: sc,
                            tags: vec!["cdp_sniffer".into()],
                            origin_packs: Vec::new(),
                            ephemeral: hit.ephemeral,
                        });
                    }
                }
            }
        }
    }

    let pack_tag = if !eq.scope.trim().is_empty() {
        format!("pack_{}", eq.scope.trim().to_ascii_lowercase())
    } else if !eq.angle.trim().is_empty() {
        format!("pack_{}", eq.angle.trim().to_ascii_lowercase())
    } else {
        String::new()
    };

    let mut seen_urls = HashSet::new();
    let mut cands: Vec<MediaCandidate> = raw_cands
        .into_iter()
        .filter(|c| !matches!(eq.desired_kind.as_str(),"photo"|"video") || c.kind==eq.desired_kind)
        .filter(|c| is_clean_media_url(&c.media_url) && seen_urls.insert(c.media_url.clone()))
        .map(|mut c| {
            let cue=q_visual.split(" -").next().unwrap_or("").trim();
            if !cue.is_empty(){c.query=cue.to_owned();}
            c.origin_packs.push(eq.selection.key());
            for id in &eq.beat_ids { c.origin_packs.push(format!("beat_{id}")); }
            if !pack_tag.is_empty() && !c.origin_packs.iter().any(|p| p == &pack_tag) {
                c.origin_packs.push(pack_tag.clone());
            }
            if !c.ephemeral {
                c.ephemeral = is_ephemeral_signed_url(&c.media_url);
            }
            c
        })
        .collect();
    cands.sort_by(|a, b| b.relevance_score.partial_cmp(&a.relevance_score).unwrap_or(std::cmp::Ordering::Equal));

    let mut seen_ev = HashSet::new();
    let dedup_evs: Vec<ArticleEvidence> = evs
        .into_iter()
        .filter(|e| seen_ev.insert(e.url.clone()))
        .collect();

    let out_idx = UniversalHuntIndex {
        mode: if has_optional {
            "hybrid_with_optional_keys".into()
        } else {
            "zero_key".into()
        },
        active_providers: active,
        queries: vec![eq.clone()],
        evidences: dedup_evs,
        candidates: cands,
    };
    if cfg.use_cache {
        let _ = net::query_cache_put("hunt_entity_v61", &cache_key, &out_idx);
    }
    Ok(out_idx)
}

/// Fan out all Zero-Key + Optional-Key providers in parallel threads from a single raw query.
pub fn hunt_universal(
    query: &str,
    scope: &str,
    phase: &str,
    cfg: &HunterConfig,
) -> Result<UniversalHuntIndex> {
    let eq = entities::build_query_bundle_from_raw(query, scope, phase);
    hunt_entity_query(&eq, cfg)
}

/// Multi-beat hunt across an entire DirectorBlueprint (optionally skipping previously tried refill queries).
pub fn hunt_blueprint_with_history(
    blueprint: &DirectorBlueprint,
    solved: Option<&SolvedTimeline>,
    siglip_threshold: f64,
    max_queries: usize,
    cfg: &HunterConfig,
    tried: Option<&HashSet<String>>,
) -> Result<UniversalHuntIndex> {
    let empty_tried = HashSet::new();
    let queries = if cfg.cluster_beats && solved.is_none() {
        plan_concept_packs_from_blueprint(blueprint, solved, siglip_threshold, max_queries)
    } else {
        plan_queries_from_blueprint_with_history(
            blueprint,
            solved,
            siglip_threshold,
            max_queries,
            tried.unwrap_or(&empty_tried),
        )
    };
    hunt_search_plan(queries,cfg)
}

/// Execute only the supplied query batch, preserving shot IDs for offline review.
pub fn hunt_search_plan(queries:Vec<EntityQuery>,cfg:&HunterConfig)->Result<UniversalHuntIndex>{
    let mut all_evs = Vec::new();
    let mut all_cands = Vec::new();
    let mut mode = "zero_key".to_string();
    let mut active_providers = Vec::new();

    for (idx, q) in queries.iter().enumerate() {
        println!(
            "Mắt Thần v6 [{}/{}] angle=\"{}\": query=\"{}\" | entity=\"{}\" | visual=\"{}\" | native=\"{}\" | beats={:?}",
            idx + 1,
            queries.len(),
            q.angle,
            q.query,
            q.entity_query,
            q.visual_query,
            q.native_query,
            q.beat_ids
        );
        if let Ok(sub) = hunt_entity_query(q, cfg) {
            if sub.mode == "hybrid_with_optional_keys" {
                mode = sub.mode;
            }
            for provider in sub.active_providers {if !active_providers.contains(&provider){active_providers.push(provider);}}
            all_evs.extend(sub.evidences);
            all_cands.extend(sub.candidates);
        }
    }

    let mut by_url = std::collections::HashMap::new();
    let mut dedup_cands:Vec<MediaCandidate>=Vec::new();
    for c in all_cands {
        let key=(c.media_url.clone(),c.scope.clone(),c.phase.clone(),norm_query_key(&c.query),c.origin_packs.iter().find(|p|p.starts_with("seek_")).cloned());
        let i=*by_url.entry(key).or_insert(dedup_cands.len());
        if i==dedup_cands.len(){dedup_cands.push(c);}else{
            let old=&mut dedup_cands[i];
            for p in c.origin_packs {if !old.origin_packs.contains(&p){old.origin_packs.push(p);}}
            old.relevance_score=old.relevance_score.max(c.relevance_score);
        }
    }
    dedup_cands.sort_by(|a, b| b.relevance_score.partial_cmp(&a.relevance_score).unwrap_or(std::cmp::Ordering::Equal));

    let mut seen_ev = HashSet::new();
    let dedup_evs: Vec<ArticleEvidence> = all_evs
        .into_iter()
        .filter(|e| seen_ev.insert(e.url.clone()))
        .collect();

    Ok(UniversalHuntIndex {
        mode,
        active_providers,
        queries,
        evidences: dedup_evs,
        candidates: dedup_cands,
    })
}

/// Multi-beat hunt across an entire DirectorBlueprint (optionally focusing ONLY on weak SolvedTimeline beats).
pub fn hunt_blueprint(
    blueprint: &DirectorBlueprint,
    solved: Option<&SolvedTimeline>,
    siglip_threshold: f64,
    max_queries: usize,
    cfg: &HunterConfig,
) -> Result<UniversalHuntIndex> {
    hunt_blueprint_with_history(blueprint, solved, siglip_threshold, max_queries, cfg, None)
}

fn selection_key(c:&MediaCandidate)->&str{
    c.origin_packs.iter().find(|p|p.starts_with("seek_")).map(String::as_str).unwrap_or("")
}

fn slice_id(c:&MediaCandidate)->String{
    stable_id("hv3v",&format!("av5|{}|{}|{}|{}|{}",c.media_url,norm_query_key(&c.query),c.scope,c.phase,selection_key(c)))
}

// Group before spending the download allowance. A search provider's title score
// only orders the bounded shortlist. Never let a title beat visual support.
fn shortlist(index:&UniversalHuntIndex,limit:usize,cache:&Path,existing:&HashSet<String>,report:&mut MaterializeReport)->Vec<(usize,Option<smart_seek::Pick>)>{
    let intents:std::collections::HashMap<_,_>=index.queries.iter().map(|q|(q.selection.key(),&q.selection)).collect();
    let default=smart_seek::Selection::default();
    let mut groups=std::collections::BTreeMap::new();
    let mut result=Vec::new();
    for (i,c) in index.candidates.iter().enumerate(){
        if c.kind!="video"{result.push((i,None));continue;}
        if limit==0{continue;}
        if existing.contains(&slice_id(c)){report.skipped_duplicates+=1;continue;}
        let key=(norm_query_key(&c.query),&c.scope,&c.phase,selection_key(c));
        groups.entry(key).or_insert_with(Vec::new).push(i);
    }
    for (_,mut group) in groups{
        group.sort_by(|&i,&j|{
            let (a,b)=(&index.candidates[i],&index.candidates[j]);
            b.relevance_score.total_cmp(&a.relevance_score).then_with(||a.media_url.cmp(&b.media_url))
        });
        let mut urls=HashSet::new();
        group.retain(|&i|urls.insert(index.candidates[i].media_url.as_str()));
        // Prefer the best result per origin before retrying the same site.
        let mut domains=HashSet::new();
        let (unique,repeat):(Vec<_>,Vec<_>)=group.into_iter().partition(|&i|{
            let c=&index.candidates[i];
            domains.insert(if c.domain.is_empty(){c.provider.to_lowercase()}else{c.domain.to_lowercase()})
        });
        let mut picks=Vec::new();
        for i in unique.into_iter().chain(repeat).take(limit.saturating_add(2)){
            let c=&index.candidates[i];
            let sid=slice_id(c);
            let cached=cache.join(format!("{sid}.mp4"));
            let metadata=cached.with_extension("pick.json");
            let saved=if cached.metadata().is_ok_and(|m|m.len()>=50000){
                fs::read(metadata).ok().and_then(|b|serde_json::from_slice::<smart_seek::Pick>(&b).ok())
            }else{None};
            let request=intents.get(selection_key(c)).copied().unwrap_or(&default);
            if let Some(p)=saved.or_else(||smart_seek::inspect(c,request)){
                picks.push((i,p));
            }else{report.rejected_quality+=1;}
        }
        picks.sort_by(|a,b|b.1.rank().total_cmp(&a.1.rank())
            .then_with(||index.candidates[a.0].media_url.cmp(&index.candidates[b.0].media_url)));
        result.extend(picks.into_iter().map(|(i,p)|(i,Some(p))));
    }
    result
}

fn copy_cached_video_slice(cand:&MediaCandidate,dest:&Path,cache_dir:&Path,pick:smart_seek::Pick)->Result<bool>{
    let sid=slice_id(cand);
    let cache_file = cache_dir.join(format!("{sid}.mp4"));

    let metadata=cache_file.with_extension("pick.json");
    let matching=fs::read(&metadata).ok().and_then(|b|serde_json::from_slice::<smart_seek::Pick>(&b).ok()).is_some_and(|v|v.start==pick.start && v.end==pick.end);
    if !matching || !cache_file.is_file() || fs::metadata(&cache_file).map(|m| m.len()).unwrap_or(0) < 50_000 {
        if cand.media_url.contains("youtube.com") || cand.media_url.contains("youtu.be") {
            let (st_s,en_s)=(pick.start,pick.end);
            let ok=sniper::sniper_download_clip(&cand.media_url,st_s,en_s,&cache_file).is_ok();
            if !ok {
                let _ = fs::remove_file(&cache_file);
                return Ok(false);
            }
        } else if is_direct_video_url(&cand.media_url) {
            let stream_url = cand.media_url.clone();
            let (st_s,dur_s)=(pick.start,pick.end-pick.start);
            let ss_arg = format!("{st_s:.2}");
            let dur_arg = format!("{dur_s:.2}");

            let mut ff_cmd = Command::new("ffmpeg");
            ff_cmd
                .args([
                    "-hide_banner",
                    "-loglevel",
                    "error",
                    "-y",
                    "-user_agent",
                    net::BROWSER_USER_AGENT,
                    "-rw_timeout",
                    "10000000",
                    "-ss",
                    &ss_arg,
                    "-t",
                    &dur_arg,
                    "-i",
                    &stream_url,
                    "-c:v",
                    "libx264",
                    "-preset",
                    "veryfast",
                    "-crf",
                    "22",
                    "-c:a",
                    "aac",
                    "-movflags",
                    "+faststart",
                ])
                .arg(&cache_file);

            let st = run_command_with_timeout(&mut ff_cmd, Duration::from_secs(28));
            match st {
                Ok(o) if o.status.success() && cache_file.is_file() => {}
                _ => {
                    let _ = fs::remove_file(&cache_file);
                    return Ok(false);
                }
            }
        } else {
            return Ok(false);
        }
    }

    fs::write(&metadata,serde_json::to_vec(&pick)?)?;
    fs::copy(&cache_file, dest)?;
    Ok(true)
}

/// Download & verify top ranked clean candidates per query into `media_dir` and append to `SourceManifest`.
pub fn materialize_index(
    index: &UniversalHuntIndex,
    manifest_path: &Path,
    media_dir: &Path,
    max_photos_per_query: usize,
    max_videos_per_query: usize,
    min_short_side: u32,
) -> Result<MaterializeReport> {
    let mut mf = if manifest_path.is_file() {
        SourceManifest::load(manifest_path)?
    } else {
        SourceManifest {
            topic: index
                .queries
                .first()
                .map(|q| q.query.clone())
                .unwrap_or_else(|| "CineCore Hunter v3".into()),
            sources: Vec::new(),
        }
    };

    let mut existing_ids: HashSet<String> = mf.sources.iter().map(|s| s.id.clone()).collect();
    let mut seen_hashes: HashSet<String> = HashSet::new();
    for s in &mf.sources {
        let p = Path::new(&s.path);
        if p.is_file() {
            if let Ok(bytes) = fs::read(p) {
                if bytes.len() <= 2_500_000 {
                    seen_hashes.insert(net::fnv1a_bytes_hex(&bytes));
                }
            }
        }
    }

    let photos_dir = media_dir.join("photos");
    let videos_dir = media_dir.join("videos");
    let cache_dir = &cinecore_ir::cache_root().join("hunter_v3");
    fs::create_dir_all(&photos_dir)?;
    fs::create_dir_all(&videos_dir)?;
    fs::create_dir_all(cache_dir)?;

    let mut report = MaterializeReport {
        added_photos: 0,
        added_videos: 0,
        rejected_quality: 0,
        skipped_duplicates: 0,
    };

    let mut photo_counts: std::collections::HashMap<(String, String, String), usize> = std::collections::HashMap::new();
    let mut video_counts: std::collections::HashMap<(String, String, String), usize> = std::collections::HashMap::new();

    for (i,pick) in shortlist(index,max_videos_per_query,cache_dir,&existing_ids,&mut report) {
        let cand=&index.candidates[i];
        let q_key = (
            format!("{}|{}",norm_query_key(&cand.query),selection_key(cand)),
            cand.scope.to_ascii_lowercase(),
            cand.phase.to_ascii_lowercase(),
        );

        if cand.kind == "photo" {
            let cnt = photo_counts.get(&q_key).copied().unwrap_or(0);
            if cnt >= max_photos_per_query {
                continue;
            }
            let sid = stable_id("hv3p", &cand.media_url);
            if existing_ids.contains(&sid) {
                report.skipped_duplicates += 1;
                continue;
            }
            let ext = if cand.media_url.to_ascii_lowercase().contains(".png") {
                "png"
            } else if cand.media_url.to_ascii_lowercase().contains(".webp") {
                "webp"
            } else {
                "jpg"
            };
            let dest = photos_dir.join(format!("{sid}.{ext}"));
            if net::http_download_file(&cand.media_url, &dest, 15, Some(15_000_000)).is_err() {
                report.rejected_quality += 1;
                continue;
            }
            if verify_downloaded_media(&dest, "photo", min_short_side.min(360)).is_err() {
                let _ = fs::remove_file(&dest);
                report.rejected_quality += 1;
                continue;
            }
            if !cand.scope.is_empty()
                && smart_seek::verify_face_if_gallery_exists(&dest, false, &cand.scope, &cand.phase)
                    == Some(false)
            {
                let _ = fs::remove_file(&dest);
                report.rejected_quality += 1;
                continue;
            }
            if let Ok(bytes) = fs::read(&dest) {
                let h = net::fnv1a_bytes_hex(&bytes);
                if !seen_hashes.insert(h) {
                    let _ = fs::remove_file(&dest);
                    report.skipped_duplicates += 1;
                    continue;
                }
            }

            let mut tags = cand.tags.clone();
            tags.push("internet_unverified".into());
            tags.extend(cand.origin_packs.iter().filter(|p|p.starts_with("beat_")).cloned());
            if !cand.scope.is_empty() && !tags.contains(&cand.scope) {
                tags.insert(0, cand.scope.clone());
            }
            let context_text: String = format!("{} | {} | {}", cand.title, cand.snippet, cand.domain)
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(360)
                .collect();
            let source_url = if cand.page_url.trim().is_empty() {
                cand.media_url.clone()
            } else {
                cand.page_url.clone()
            };
            mf.sources.push(SourceEntry {
                observations: Vec::new(),
                id: sid.clone(),
                title: cand.title.clone(),
                path: dest.to_string_lossy().to_string(),
                phase: if cand.phase.is_empty() {
                    "now".into()
                } else {
                    cand.phase.clone()
                },
                tags,
                context_text,
                source_url,
                origin_packs: cand.origin_packs.clone(),
                ephemeral: cand.ephemeral,
                page_url: cand.page_url.clone(),
            });
            existing_ids.insert(sid);
            *photo_counts.entry(q_key).or_insert(0) += 1;
            report.added_photos += 1;
        } else if cand.kind == "video" {
            let cnt = video_counts.get(&q_key).copied().unwrap_or(0);
            if cnt >= max_videos_per_query {
                continue;
            }
            let Some(pick)=pick else{continue;};
            let sid=slice_id(cand);
            if existing_ids.contains(&sid) {
                report.skipped_duplicates += 1;
                continue;
            }
            let dest = videos_dir.join(format!("{sid}.mp4"));
            match copy_cached_video_slice(cand, &dest, cache_dir,pick) {
                Ok(true) => {}
                _ => {
                    report.rejected_quality += 1;
                    continue;
                }
            }
            if verify_downloaded_media(&dest, "video", min_short_side.min(360)).is_err() {
                let _ = fs::remove_file(&dest);
                report.rejected_quality += 1;
                continue;
            }
            if !cand.scope.is_empty()
                && smart_seek::verify_face_if_gallery_exists(&dest, true, &cand.scope, &cand.phase)
                    == Some(false)
            {
                let _ = fs::remove_file(&dest);
                report.rejected_quality += 1;
                continue;
            }
            let mut tags = cand.tags.clone();
            tags.push("internet_unverified".into());
            tags.push(format!("slice_origin_ms_{}",(pick.start*1000.).round() as u64));
            if pick.caption{tags.push("caption_anchor_unverified".into());}
            tags.extend(cand.origin_packs.iter().filter(|p|p.starts_with("beat_")).cloned());
            if !cand.scope.is_empty() && !tags.contains(&cand.scope) {
                tags.insert(0, cand.scope.clone());
            }
            let context_text: String = format!("{} | {} | {}", cand.title, cand.snippet, cand.domain)
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(360)
                .collect();
            let source_url = if cand.page_url.trim().is_empty() {
                cand.media_url.clone()
            } else {
                cand.page_url.clone()
            };
            mf.sources.push(SourceEntry {
                observations: Vec::new(),
                id: sid.clone(),
                title: cand.title.clone(),
                path: dest.to_string_lossy().to_string(),
                phase: if cand.phase.is_empty() {
                    "then".into()
                } else {
                    cand.phase.clone()
                },
                tags,
                context_text,
                source_url,
                origin_packs: cand.origin_packs.clone(),
                ephemeral: cand.ephemeral,
                page_url: cand.page_url.clone(),
            });
            existing_ids.insert(sid);
            *video_counts.entry(q_key).or_insert(0) += 1;
            report.added_videos += 1;
        }
    }

    mf.save(manifest_path)?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cinecore_ir::{BeatTier, MediaMode, Mood, StoryNode};

    #[test]
    fn firewall_blocks_watermarks_and_junk_urls() {
        assert!(!is_clean_media_url("https://media.gettyimages.com/id/1234/photo.jpg"));
        assert!(!is_clean_media_url("https://image.shutterstock.com/z/stock-photo.jpg"));
        assert!(!is_clean_media_url("https://c8.alamy.com/comp/ABC/actor.jpg"));
        assert!(!is_clean_media_url("https://example.com/favicon.ico"));
        assert!(!is_clean_media_url("https://example.com/badge.svg"));
        assert!(!is_clean_media_url("data:image/png;base64,AAA"));

        assert!(is_clean_media_url("https://upload.wikimedia.org/wikipedia/commons/a/a1/Actor_2025.jpg"));
        assert!(is_clean_media_url("https://image.tmdb.org/t/p/original/abc123.jpg"));
        assert!(is_clean_media_url("https://cdn.example-news.com/images/premiere-2026.jpg"));

        assert!(is_blocked_page_domain("https://www.instagram.com/p/123/"));
        assert!(is_blocked_page_domain("https://www.gettyimages.com/photos/actor"));
        assert!(!is_blocked_page_domain("https://en.wikipedia.org/wiki/The_Machinist"));
    }

    #[test]
    fn parses_ddg_lite_and_bing_news_rss() {
        let ddg_html = r#"
            <a href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fen.wikipedia.org%2Fwiki%2FThe_Machinist&amp;rut=123">Wiki</a>
            <a href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fwww.imdb.com%2Ftitle%2Ftt0361862%2F&amp;rut=456">IMDb</a>
            <a href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fen.wikipedia.org%2Fwiki%2FThe_Machinist&amp;rut=789">Dup</a>
        "#;
        let links = providers::parse_ddg_lite_links(ddg_html);
        assert_eq!(
            links,
            vec![
                "https://en.wikipedia.org/wiki/The_Machinist",
                "https://www.imdb.com/title/tt0361862/"
            ]
        );

        let rss_xml = r#"
        <rss><channel>
          <item>
            <title>Christian Bale returns for Madden role</title>
            <link>http://www.bing.com/news/apiclick.aspx?ref=FexRss&amp;url=https%3a%2f%2ffandomwire.com%2fbale-madden%2f&amp;c=9</link>
            <description>Intense transformation &amp; premiere photos.</description>
            <pubDate>Thu, 10 Dec 2026 08:00:00 GMT</pubDate>
            <News:Image>https://cdn.fandomwire.com/bale-lead.jpg</News:Image>
          </item>
        </channel></rss>"#;
        let items = providers::parse_bing_news_rss(rss_xml);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].article_url, "https://fandomwire.com/bale-madden/");
        assert_eq!(items[0].image_url, "https://cdn.fandomwire.com/bale-lead.jpg");
        assert!(items[0].title.contains("Christian Bale"));
    }

    #[test]
    fn html_sniffer_extracts_og_jsonld_and_filters_watermarks() {
        let html = r#"
        <html><head>
            <title>Test Page | Daily Cinema</title>
            <meta property="og:title" content="Christian Bale Shocks Fans at 2026 Premiere">
            <meta property="og:description" content="New red carpet photos show Bale looking unrecognizable.">
            <meta property="article:published_time" content="2026-11-04T12:00:00Z">
            <meta property="og:image" content="/assets/hero-bale-2026.jpg">
            <script type="application/ld+json">
            {
              "@type": "NewsArticle",
              "headline": "Christian Bale 2026 Premiere",
              "image": ["https://media.gettyimages.com/watermark.jpg", "https://static.example.org/hd/bale-stage.png"]
            }
            </script>
        </head><body>
            <img src="https://example.org/favicon.ico" />
            <img data-src="/photos/cast-group.jpg" />
        </body></html>
        "#;
        let (ev, cands) = parse_html_evidence(
            "https://news.example.org/articles/bale-2026",
            html,
            "Christian Bale 2026 Premiere",
            "char_bale",
            "now",
            5,
        );
        assert_eq!(ev.headline, "Christian Bale 2026 Premiere");
        assert_eq!(ev.published_date, "2026-11-04T12:00:00Z");
        assert_eq!(ev.lead_image_url, "https://news.example.org/assets/hero-bale-2026.jpg");
        assert!(cands.iter().all(|c| !c.media_url.contains("gettyimages") && !c.media_url.contains("favicon")));
        assert!(cands.iter().any(|c| c.media_url == "https://static.example.org/hd/bale-stage.png"));
        assert!(cands.iter().any(|c| c.media_url == "https://news.example.org/photos/cast-group.jpg"));
    }

    #[test]
    fn command_timeout_kills_slow_child() {
        let mut cmd = Command::new("powershell");
        cmd.args(["-NoProfile", "-Command", "Start-Sleep -Seconds 5"]);
        let t0 = std::time::Instant::now();
        let res = run_command_with_timeout(&mut cmd, Duration::from_millis(400));
        assert!(res.is_err());
        assert!(t0.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn blueprint_planner_prioritizes_weak_beats_with_scope() {
        let bp = DirectorBlueprint {
            project_name: "p".into(),
            video_title: "t".into(),
            watermark_label: "CC".into(),
            voice_path: "".into(),
            srt_path: "".into(),
            bgm_path: "".into(),
            nodes: vec![
                StoryNode {
                    id: 1, start_ms: 0, end_ms: 3000,
                    narration: "Strong already".into(), visual_cue: "Macaulay Culkin Home Alone".into(),
                    tier: BeatTier::Broll, media_mode: MediaMode::Film, mood: Mood::Neutral,
                    section_number: Some(1), section_title: "Macaulay Culkin".into(),
                    is_hook: false, is_title_card: false, is_section_start: true,
                    lower_third_label: "".into(), required_source_id: None,
                    required_scope: Some("char_01".into()), required_phase: Some("then".into()),
                    quote_keywords: vec![], required_scene_id: None, preferred_scene_ids: vec![],
                    required_characters: vec![], dense_2fps_action: false, narrative_arc: None, ..Default::default()
                },
                StoryNode {
                    id: 2, start_ms: 3000, end_ms: 7000,
                    narration: "Today Mara Wilson speaks about Matilda".into(), visual_cue: "Mara Wilson 2026 portrait".into(),
                    tier: BeatTier::Hero, media_mode: MediaMode::Photo, mood: Mood::Reflective,
                    section_number: Some(34), section_title: "Mara Wilson".into(),
                    is_hook: false, is_title_card: false, is_section_start: false,
                    lower_third_label: "".into(), required_source_id: None,
                    required_scope: Some("char_34".into()), required_phase: Some("now".into()),
                    quote_keywords: vec![], required_scene_id: None, preferred_scene_ids: vec![],
                    required_characters: vec![], dense_2fps_action: false, narrative_arc: None, ..Default::default()
                },
            ],
            ..Default::default()
        };
        let solved = SolvedTimeline {
            project_name: "p".into(), video_title: "t".into(), cartridge_name: "top15_docu".into(),
            voice_path: "".into(), srt_path: "".into(), bgm_path: "".into(), watermark_label: "CC".into(),
            nodes: vec![
                cinecore_ir::SolvedNode {
                    node: bp.nodes[0].clone(),
                    chosen_atom_id: Some("a1".into()),
                    top_candidates: vec![cinecore_ir::CandidatePick { window: None, visual_similarity: None, atom_id: "a1".into(), score: 10.0, reason: "SigLIP=0.1450".into() }],
                    ..Default::default()
                },
                cinecore_ir::SolvedNode {
                    node: bp.nodes[1].clone(),
                    chosen_atom_id: Some("a2".into()),
                    top_candidates: vec![cinecore_ir::CandidatePick { window: None, visual_similarity: None, atom_id: "a2".into(), score: 5.0, reason: "SigLIP=0.0610".into() }],
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let qs = plan_queries_from_blueprint(&bp, Some(&solved), 0.088, 10);
        assert_eq!(qs.len(), 1);
        assert_eq!(qs[0].scope, "char_34");
        assert_eq!(qs[0].phase, "now");
        assert_eq!(qs[0].beat_ids, vec![2]);
        assert!(qs[0].query.contains("Mara Wilson"));
    }
}
