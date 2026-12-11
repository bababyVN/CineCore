use crate::firewall::{is_blocked_page_domain, is_clean_media_url, score_candidate};
use crate::net::{extract_domain, html_unescape, http_get_text, resolve_url, stable_id, strip_html};
use crate::{ArticleEvidence, MediaCandidate};
use anyhow::{bail, Result};
use regex::Regex;
use serde_json::Value;
use std::collections::HashSet;
use std::sync::OnceLock;

fn extract_attr(tag: &str, attr_name: &str) -> Option<String> {
    let pat = format!(r#"(?i)\b{attr_name}\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'=<>`]+))"#);
    let re = Regex::new(&pat).ok()?;
    let cap = re.captures(tag)?;
    cap.get(1)
        .or_else(|| cap.get(2))
        .or_else(|| cap.get(3))
        .map(|m| html_unescape(m.as_str()).trim().to_string())
        .filter(|s| !s.is_empty())
}

fn collect_meta_map(html: &str) -> Vec<(String, String)> {
    static META_RE: OnceLock<Regex> = OnceLock::new();
    let re = META_RE.get_or_init(|| Regex::new(r"(?is)<meta\b[^>]*>").unwrap());
    let mut pairs = Vec::new();
    for m in re.find_iter(html) {
        let tag = m.as_str();
        let key = extract_attr(tag, "property")
            .or_else(|| extract_attr(tag, "name"))
            .or_else(|| extract_attr(tag, "itemprop"));
        let val = extract_attr(tag, "content");
        if let (Some(k), Some(v)) = (key, val) {
            pairs.push((k.to_ascii_lowercase(), v));
        }
    }
    pairs
}

fn meta_lookup(metas: &[(String, String)], keys: &[&str]) -> String {
    for target in keys {
        for (k, v) in metas {
            if k == target && !v.trim().is_empty() {
                return v.trim().to_string();
            }
        }
    }
    String::new()
}

fn collect_json_ld_fields(html: &str, base_url: &str) -> (Option<String>, Option<String>, Vec<String>) {
    static LD_RE: OnceLock<Regex> = OnceLock::new();
    let re = LD_RE.get_or_init(|| {
        Regex::new(r#"(?is)<script[^>]+type\s*=\s*["']application/ld\+json["'][^>]*>(.*?)</script>"#).unwrap()
    });
    let mut headline: Option<String> = None;
    let mut date_pub: Option<String> = None;
    let mut images: Vec<String> = Vec::new();

    fn walk_ld(
        v: &Value,
        base_url: &str,
        headline: &mut Option<String>,
        date_pub: &mut Option<String>,
        images: &mut Vec<String>,
    ) {
        match v {
            Value::Object(map) => {
                if headline.is_none() {
                    if let Some(h) = map.get("headline").and_then(|x| x.as_str()) {
                        let s = h.trim();
                        if !s.is_empty() {
                            *headline = Some(s.to_string());
                        }
                    }
                }
                if date_pub.is_none() {
                    if let Some(d) = map.get("datePublished").and_then(|x| x.as_str()) {
                        let s = d.trim();
                        if !s.is_empty() {
                            *date_pub = Some(s.to_string());
                        }
                    }
                }
                if let Some(img) = map.get("image") {
                    match img {
                        Value::String(s) => {
                            if let Some(u) = resolve_url(base_url, s) {
                                images.push(u);
                            }
                        }
                        Value::Array(arr) => {
                            for item in arr {
                                if let Some(s) = item.as_str() {
                                    if let Some(u) = resolve_url(base_url, s) {
                                        images.push(u);
                                    }
                                } else if let Some(s) = item.get("url").and_then(|u| u.as_str()) {
                                    if let Some(u) = resolve_url(base_url, s) {
                                        images.push(u);
                                    }
                                }
                            }
                        }
                        Value::Object(obj) => {
                            if let Some(s) = obj.get("url").and_then(|u| u.as_str()) {
                                if let Some(u) = resolve_url(base_url, s) {
                                    images.push(u);
                                }
                            }
                        }
                        _ => {}
                    }
                }
                for val in map.values() {
                    if val.is_object() || val.is_array() {
                        walk_ld(val, base_url, headline, date_pub, images);
                    }
                }
            }
            Value::Array(arr) => {
                for item in arr {
                    walk_ld(item, base_url, headline, date_pub, images);
                }
            }
            _ => {}
        }
    }

    for cap in re.captures_iter(html) {
        let body = cap.get(1).map(|m| m.as_str().trim()).unwrap_or("");
        if let Ok(v) = serde_json::from_str::<Value>(body) {
            walk_ld(&v, base_url, &mut headline, &mut date_pub, &mut images);
        }
    }
    (headline, date_pub, images)
}

/// Pure parsing of HTML into structured ArticleEvidence + ranked clean MediaCandidates.
pub fn parse_html_evidence(
    page_url: &str,
    html: &str,
    query: &str,
    scope: &str,
    phase: &str,
    max_candidates: usize,
) -> (ArticleEvidence, Vec<MediaCandidate>) {
    static TITLE_RE: OnceLock<Regex> = OnceLock::new();
    static IMG_RE: OnceLock<Regex> = OnceLock::new();
    let title_re = TITLE_RE.get_or_init(|| Regex::new(r"(?is)<title[^>]*>(.*?)</title>").unwrap());
    let img_re = IMG_RE.get_or_init(|| Regex::new(r"(?is)<img\b[^>]*>").unwrap());

    let metas = collect_meta_map(html);
    let (ld_headline, ld_date, ld_images) = collect_json_ld_fields(html, page_url);

    let html_title = title_re
        .captures(html)
        .and_then(|c| c.get(1))
        .map(|m| strip_html(m.as_str()))
        .unwrap_or_default();

    let og_title = meta_lookup(&metas, &["og:title", "twitter:title"]);
    let headline = ld_headline
        .filter(|s| !s.is_empty())
        .or_else(|| if !og_title.is_empty() { Some(og_title) } else { None })
        .unwrap_or(html_title);

    let snippet = meta_lookup(&metas, &["og:description", "description", "twitter:description"]);
    let published_date = ld_date.unwrap_or_else(|| {
        meta_lookup(
            &metas,
            &["article:published_time", "og:published_time", "pubdate", "date"],
        )
    });

    let mut raw_image_urls: Vec<String> = Vec::new();
    for key in ["og:image", "og:image:secure_url", "twitter:image", "twitter:image:src"] {
        for (k, v) in &metas {
            if k == key {
                if let Some(u) = resolve_url(page_url, v) {
                    raw_image_urls.push(u);
                }
            }
        }
    }
    raw_image_urls.extend(ld_images);

    for m in img_re.find_iter(html).take(40) {
        let tag = m.as_str();
        for attr in ["data-src", "data-lazy-src", "data-original", "src"] {
            if let Some(src) = extract_attr(tag, attr) {
                if let Some(u) = resolve_url(page_url, &src) {
                    raw_image_urls.push(u);
                    break;
                }
            }
        }
    }

    let mut video_urls: Vec<String> = Vec::new();
    for key in ["og:video", "og:video:url", "og:video:secure_url"] {
        for (k, v) in &metas {
            if k == key {
                if let Some(u) = resolve_url(page_url, v) {
                    if is_clean_media_url(&u) && !video_urls.contains(&u) {
                        video_urls.push(u);
                    }
                }
            }
        }
    }

    let mut seen = HashSet::new();
    let mut clean_images = Vec::new();
    for u in raw_image_urls {
        if is_clean_media_url(&u) && seen.insert(u.clone()) {
            clean_images.push(u);
        }
    }

    let domain = extract_domain(page_url);
    let lead_image_url = clean_images.first().cloned().unwrap_or_default();
    let extra_images: Vec<String> = clean_images.iter().skip(1).take(max_candidates).cloned().collect();

    let eff_query = if query.trim().is_empty() {
        headline.as_str()
    } else {
        query
    };

    let mut candidates = Vec::new();
    for img_url in clean_images.into_iter().take(max_candidates) {
        let title_str = if headline.is_empty() {
            domain.clone()
        } else {
            headline.chars().take(120).collect()
        };
        let sc = score_candidate(eff_query, &title_str, &snippet, &img_url, "web_sniffer", 0, 0, phase);
        candidates.push(MediaCandidate {
            candidate_id: stable_id("ws", &img_url),
            query: eff_query.to_string(),
            scope: scope.to_string(),
            phase: phase.to_string(),
            provider: "web_sniffer".to_string(),
            domain: domain.clone(),
            kind: "photo".to_string(),
            title: title_str,
            media_url: img_url.clone(),
            page_url: page_url.to_string(),
            thumb_url: img_url,
            snippet: snippet.chars().take(240).collect(),
            width: 0,
            height: 0,
            duration_s: 0.0,
            relevance_score: sc,
            tags: vec!["web_sniffer".into(), domain.clone()],
        });
    }

    let evidence = ArticleEvidence {
        url: page_url.to_string(),
        domain,
        headline: headline.chars().take(180).collect(),
        published_date,
        snippet: snippet.chars().take(320).collect(),
        lead_image_url,
        extra_images,
        video_urls,
    };
    (evidence, candidates)
}

/// Fetch and sniff a public webpage safely with watermark/login-wall filtering.
pub fn sniff_webpage(
    url: &str,
    query: &str,
    scope: &str,
    phase: &str,
    timeout_secs: u64,
    max_candidates: usize,
) -> Result<(ArticleEvidence, Vec<MediaCandidate>)> {
    if is_blocked_page_domain(url) {
        bail!("Blocked or watermarked domain skipped by firewall: {url}");
    }
    let html = http_get_text(
        url,
        &[("Accept", "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8")],
        timeout_secs,
        Some(1_500_000),
    )?;
    Ok(parse_html_evidence(url, &html, query, scope, phase, max_candidates))
}
