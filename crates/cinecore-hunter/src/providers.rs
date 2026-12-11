use crate::firewall::{
    is_blocked_page_domain, is_clean_candidate_text, is_clean_media_url, score_candidate,
};
use crate::net::{
    extract_domain, html_unescape, http_get_json, http_get_text, percent_decode, percent_encode,
    run_command_with_timeout, stable_id, strip_html,
};
use crate::sniffer::sniff_webpage;
use crate::{ArticleEvidence, MediaCandidate};
use regex::Regex;
use serde_json::Value;
use std::collections::HashSet;
use std::path::Path;
use std::process::Command;
use std::sync::OnceLock;
use std::thread;
use std::time::Duration;

fn mk_candidate(
    prefix: &str,
    query: &str,
    scope: &str,
    phase: &str,
    provider: &str,
    kind: &str,
    title: &str,
    media_url: &str,
    page_url: &str,
    thumb_url: &str,
    snippet: &str,
    width: u32,
    height: u32,
    duration_s: f64,
    extra_tags: &[&str],
) -> Option<MediaCandidate> {
    if !is_clean_media_url(media_url) || !is_clean_candidate_text(title, snippet) {
        return None;
    }
    let clean_title: String = title.trim().chars().take(120).collect();
    let clean_snip: String = snippet.trim().chars().take(240).collect();
    let score = score_candidate(
        query,
        &clean_title,
        &clean_snip,
        media_url,
        provider,
        width,
        height,
        phase,
    );
    let mut tags: Vec<String> = vec![provider.to_string(), kind.to_string()];
    for t in extra_tags {
        if !t.is_empty() && !tags.iter().any(|x| x == t) {
            tags.push((*t).to_string());
        }
    }
    Some(MediaCandidate {
        candidate_id: stable_id(prefix, media_url),
        query: query.to_string(),
        scope: scope.to_string(),
        phase: phase.to_string(),
        provider: provider.to_string(),
        domain: extract_domain(if page_url.is_empty() { media_url } else { page_url }),
        kind: kind.to_string(),
        title: clean_title,
        media_url: media_url.to_string(),
        page_url: page_url.to_string(),
        thumb_url: if thumb_url.is_empty() {
            media_url.to_string()
        } else {
            thumb_url.to_string()
        },
        snippet: clean_snip,
        width,
        height,
        duration_s,
        relevance_score: score,
        tags,
    })
}

/// Zero-Key Provider 1: English Wikipedia Search + HD PageImages + Extracts
pub fn query_wikipedia(query: &str, scope: &str, phase: &str, limit: usize) -> Vec<MediaCandidate> {
    let url = format!(
        "https://en.wikipedia.org/w/api.php?action=query&format=json&generator=search&gsrsearch={}&gsrlimit={}&prop=pageimages|extracts|info&piprop=original|thumbnail&inprop=url&exintro=1&explaintext=1&pithumbsize=1280",
        percent_encode(query),
        limit.clamp(1, 8)
    );
    let Ok(v) = http_get_json(&url, &[], 10) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let Some(pages) = v.pointer("/query/pages").and_then(|p| p.as_object()) else {
        return out;
    };
    for pg in pages.values() {
        let orig = pg.get("original");
        let thumb = pg.get("thumbnail");
        let (img_url, w, h) = if let Some(o) = orig {
            let ou = o.get("source").and_then(|s| s.as_str()).unwrap_or("");
            let ow = o.get("width").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
            let oh = o.get("height").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
            let low = ou.to_lowercase();
            if !ou.is_empty() && (low.ends_with(".jpg") || low.ends_with(".jpeg") || low.ends_with(".png")) && ow.max(oh) <= 5000 {
                (ou, ow, oh)
            } else if let Some(t) = thumb {
                (
                    t.get("source").and_then(|s| s.as_str()).unwrap_or(""),
                    t.get("width").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
                    t.get("height").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
                )
            } else {
                continue;
            }
        } else if let Some(t) = thumb {
            (
                t.get("source").and_then(|s| s.as_str()).unwrap_or(""),
                t.get("width").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
                t.get("height").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
            )
        } else {
            continue;
        };
        if w.min(h) < 420 {
            continue;
        }
        let title = pg.get("title").and_then(|t| t.as_str()).unwrap_or("");
        let page_url = pg.get("fullurl").and_then(|u| u.as_str()).unwrap_or("");
        let extract = pg.get("extract").and_then(|e| e.as_str()).unwrap_or("");
        if let Some(c) = mk_candidate(
            "wp",
            query,
            scope,
            phase,
            "wikipedia",
            "photo",
            title,
            img_url,
            page_url,
            img_url,
            extract,
            w,
            h,
            0.0,
            &["wikipedia", "verified_entity"],
        ) {
            out.push(c);
        }
    }
    out
}

fn fetch_wikimedia_pages(search_term: &str, limit: usize) -> Option<serde_json::Map<String, Value>> {
    let url = format!(
        "https://commons.wikimedia.org/w/api.php?action=query&format=json&generator=search&gsrnamespace=6&gsrsearch={}filetype%3Abitmap&gsrlimit={}&prop=imageinfo&iiprop=url|size|mime&iiurlwidth=1280",
        percent_encode(&format!("{search_term} ")),
        (limit * 2).clamp(4, 16)
    );
    let v = http_get_json(&url, &[], 10).ok()?;
    let pages = v.pointer("/query/pages")?.as_object()?.clone();
    if pages.is_empty() {
        None
    } else {
        Some(pages)
    }
}

/// Zero-Key Provider 2: Wikimedia Commons HD Bitmaps (direct originals + query relaxation)
pub fn query_wikimedia(query: &str, scope: &str, phase: &str, limit: usize) -> Vec<MediaCandidate> {
    let words: Vec<&str> = query.split_whitespace().collect();
    let mut attempts: Vec<String> = vec![query.to_string()];
    if words.len() > 3 {
        attempts.push(words[..3].join(" "));
    }
    if words.len() > 2 {
        attempts.push(words[..2].join(" "));
    }

    let mut pages_opt = None;
    for term in &attempts {
        if let Some(p) = fetch_wikimedia_pages(term, limit) {
            pages_opt = Some(p);
            break;
        }
    }
    let Some(pages) = pages_opt else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for pg in pages.values() {
        let Some(info) = pg.pointer("/imageinfo/0") else {
            continue;
        };
        let mime = info.get("mime").and_then(|m| m.as_str()).unwrap_or("");
        if mime != "image/jpeg" && mime != "image/png" {
            continue;
        }
        let w = info.get("width").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
        let h = info.get("height").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
        let file_size = info.get("size").and_then(|x| x.as_u64()).unwrap_or(0);
        if w.min(h) < 500 {
            continue;
        }
        // Prefer direct original URL (avoids Wikimedia dynamic /thumb/ rate-limit errors) when <= 12MB
        let orig_url = info.get("url").and_then(|u| u.as_str()).unwrap_or("");
        let orig_clean = orig_url.split('?').next().unwrap_or(orig_url);
        let thumb_url = info.get("thumburl").and_then(|u| u.as_str()).unwrap_or("");
        let hd_url = if !orig_clean.is_empty() && (file_size == 0 || file_size <= 12_000_000) {
            orig_clean
        } else if !thumb_url.is_empty() {
            thumb_url
        } else {
            orig_clean
        };
        let title = pg
            .get("title")
            .and_then(|t| t.as_str())
            .unwrap_or("")
            .trim_start_matches("File:");
        if let Some(c) = mk_candidate(
            "wm",
            query,
            scope,
            phase,
            "wikimedia",
            "photo",
            title,
            hd_url,
            hd_url,
            hd_url,
            title,
            w,
            h,
            0.0,
            &["wikimedia", "cc"],
        ) {
            out.push(c);
            if out.len() >= limit {
                break;
            }
        }
    }
    out
}

/// Zero-Key Provider 3: Openverse Creative Commons High-Res Images (skips Flickr 33B hotlink stubs)
pub fn query_openverse(query: &str, scope: &str, phase: &str, limit: usize) -> Vec<MediaCandidate> {
    let urls = [
        format!(
            "https://api.openverse.org/v1/images/?q={}&source=wikimedia,stocksnap,rawpixel,smithsonian,nasa,wordpress&page_size={}",
            percent_encode(query),
            (limit * 2).clamp(6, 20)
        ),
        format!(
            "https://api.openverse.org/v1/images/?q={}&page_size={}",
            percent_encode(query),
            20
        ),
    ];
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for url in &urls {
        let Ok(v) = http_get_json(url, &[("Accept", "application/json")], 10) else {
            continue;
        };
        let Some(results) = v.get("results").and_then(|r| r.as_array()) else {
            continue;
        };
        for r in results {
            let img_url = r.get("url").and_then(|u| u.as_str()).unwrap_or("");
            if img_url.is_empty() || img_url.contains("staticflickr.com") || !seen.insert(img_url.to_string()) {
                continue;
            }
            let thumb = r.get("thumbnail").and_then(|u| u.as_str()).unwrap_or(img_url);
            let page_url = r.get("foreign_landing_url").and_then(|u| u.as_str()).unwrap_or(img_url);
            let title = r.get("title").and_then(|t| t.as_str()).unwrap_or(query);
            let w = r.get("width").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
            let h = r.get("height").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
            if w > 0 && h > 0 && w.min(h) < 480 {
                continue;
            }
            if let Some(c) = mk_candidate(
                "ov",
                query,
                scope,
                phase,
                "openverse",
                "photo",
                title,
                img_url,
                page_url,
                thumb,
                title,
                w,
                h,
                0.0,
                &["openverse", "cc"],
            ) {
                out.push(c);
                if out.len() >= limit {
                    return out;
                }
            }
        }
        if !out.is_empty() {
            break;
        }
    }
    out
}

/// Zero-Key Provider 4: TVMaze Public Film/Series/Actor Portraits
pub fn query_tvmaze(query: &str, scope: &str, phase: &str, limit: usize) -> Vec<MediaCandidate> {
    let mut out = Vec::new();
    let endpoints = [
        ("shows", format!("https://api.tvmaze.com/search/shows?q={}", percent_encode(query))),
        ("people", format!("https://api.tvmaze.com/search/people?q={}", percent_encode(query))),
    ];
    for (kind_tag, url) in endpoints {
        let Ok(v) = http_get_json(&url, &[], 8) else {
            continue;
        };
        let Some(arr) = v.as_array() else {
            continue;
        };
        for item in arr.iter().take(limit.clamp(1, 4)) {
            let key = if kind_tag == "shows" { "show" } else { "person" };
            let Some(obj) = item.get(key) else {
                continue;
            };
            let img_url = obj
                .pointer("/image/original")
                .and_then(|u| u.as_str())
                .or_else(|| obj.pointer("/image/medium").and_then(|u| u.as_str()))
                .unwrap_or("");
            if img_url.is_empty() {
                continue;
            }
            let name = obj.get("name").and_then(|n| n.as_str()).unwrap_or(query);
            let page = obj.get("url").and_then(|u| u.as_str()).unwrap_or("");
            let summary = obj.get("summary").and_then(|s| s.as_str()).map(strip_html).unwrap_or_default();
            if let Some(c) = mk_candidate(
                "tv",
                query,
                scope,
                phase,
                "tvmaze",
                "photo",
                name,
                img_url,
                page,
                img_url,
                &summary,
                0,
                0,
                0.0,
                &["tvmaze", kind_tag],
            ) {
                out.push(c);
            }
        }
    }
    out
}

/// Zero-Key Provider 5: Internet Archive Public Domain Video Streams
pub fn query_archive_org(query: &str, scope: &str, phase: &str, limit: usize) -> Vec<MediaCandidate> {
    let q = percent_encode(&format!("({query}) AND mediatype:movies"));
    let url = format!(
        "https://archive.org/advancedsearch.php?q={q}&fl[]=identifier,title,description&rows={}&output=json",
        limit.clamp(1, 5)
    );
    let Ok(v) = http_get_json(&url, &[], 10) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let Some(docs) = v.pointer("/response/docs").and_then(|d| d.as_array()) else {
        return out;
    };
    for doc in docs.iter().take(limit.clamp(1, 5)) {
        let Some(ident) = doc.get("identifier").and_then(|x| x.as_str()) else {
            continue;
        };
        let meta_url = format!("https://archive.org/metadata/{ident}");
        let Ok(meta) = http_get_json(&meta_url, &[], 8) else {
            continue;
        };
        let Some(files) = meta.get("files").and_then(|f| f.as_array()) else {
            continue;
        };
        let mut mp4_name = None;
        let mut dur_s = 0.0f64;
        for f in files {
            let name = f.get("name").and_then(|n| n.as_str()).unwrap_or("");
            if name.to_ascii_lowercase().ends_with(".mp4") && !name.to_ascii_lowercase().contains("512kb") {
                let sz: u64 = f.get("size").and_then(|s| s.as_str()).and_then(|s| s.parse().ok()).unwrap_or(0);
                if sz > 200_000 && sz < 1_500_000_000 {
                    mp4_name = Some(name.to_string());
                    dur_s = f.get("length").and_then(|l| l.as_str()).and_then(|l| l.parse().ok()).unwrap_or(0.0);
                    break;
                }
            }
        }
        let Some(fname) = mp4_name else { continue };
        let stream_url = format!(
            "https://archive.org/download/{ident}/{}",
            percent_encode(&fname).replace('+', "%20")
        );
        let title = doc.get("title").and_then(|t| t.as_str()).unwrap_or(ident);
        let desc = doc.get("description").and_then(|d| d.as_str()).map(strip_html).unwrap_or_default();
        if let Some(c) = mk_candidate(
            "ia",
            query,
            scope,
            phase,
            "archive_org",
            "video",
            title,
            &stream_url,
            &format!("https://archive.org/details/{ident}"),
            &format!("https://archive.org/services/img/{ident}"),
            &desc,
            0,
            0,
            dur_s,
            &["archive_org", "public_domain"],
        ) {
            out.push(c);
        }
    }
    out
}

pub(crate) fn parse_ddg_lite_links(html: &str) -> Vec<String> {
    static UDDG_RE: OnceLock<Regex> = OnceLock::new();
    let re = UDDG_RE.get_or_init(|| Regex::new(r#"uddg=([^&"'<> ]+)"#).unwrap());
    let mut seen = HashSet::new();
    let mut urls = Vec::new();
    for cap in re.captures_iter(html) {
        if let Some(raw) = cap.get(1) {
            let decoded = html_unescape(&percent_decode(raw.as_str()));
            if (decoded.starts_with("https://") || decoded.starts_with("http://"))
                && !decoded.contains("duckduckgo.com")
                && seen.insert(decoded.clone())
            {
                urls.push(decoded);
            }
        }
    }
    urls
}

/// Zero-Key Provider 6: DuckDuckGo Lite Search + Parallel Public Page Sniffer
pub fn query_ddg_lite_and_sniff(
    query: &str,
    scope: &str,
    phase: &str,
    limit: usize,
    enable_sniff: bool,
) -> (Vec<ArticleEvidence>, Vec<MediaCandidate>) {
    let url = format!("https://lite.duckduckgo.com/lite/?q={}", percent_encode(query));
    let Ok(html) = http_get_text(&url, &[], 10, Some(600_000)) else {
        return (Vec::new(), Vec::new());
    };
    let links = parse_ddg_lite_links(&html);

    let mut evs = Vec::new();
    let mut cands = Vec::new();
    let mut sniff_targets = Vec::new();

    for link in links {
        if link.contains("youtube.com/watch") || link.contains("youtu.be/") {
            if let Some(c) = mk_candidate(
                "ytd",
                query,
                scope,
                phase,
                "youtube_meta",
                "video",
                query,
                &link,
                &link,
                "",
                "Found via DuckDuckGo web search",
                0,
                0,
                0.0,
                &["youtube", "ddg_discovery"],
            ) {
                cands.push(c);
            }
            continue;
        }
        if !is_blocked_page_domain(&link) && sniff_targets.len() < limit.clamp(1, 5) {
            sniff_targets.push(link);
        }
    }

    if enable_sniff && !sniff_targets.is_empty() {
        let results: Vec<Option<(ArticleEvidence, Vec<MediaCandidate>)>> = thread::scope(|s| {
            let handles: Vec<_> = sniff_targets
                .iter()
                .map(|target| {
                    s.spawn(move || sniff_webpage(target, query, scope, phase, 8, 3).ok())
                })
                .collect();
            handles.into_iter().map(|h| h.join().ok().flatten()).collect()
        });
        for item in results.into_iter().flatten() {
            evs.push(item.0);
            cands.extend(item.1);
        }
    }

    (evs, cands)
}

#[derive(Debug, Clone)]
pub(crate) struct BingRssItem {
    pub title: String,
    pub article_url: String,
    pub pub_date: String,
    pub description: String,
    pub image_url: String,
}

pub(crate) fn parse_bing_news_rss(xml: &str) -> Vec<BingRssItem> {
    static ITEM_RE: OnceLock<Regex> = OnceLock::new();
    static TITLE_RE: OnceLock<Regex> = OnceLock::new();
    static LINK_RE: OnceLock<Regex> = OnceLock::new();
    static DESC_RE: OnceLock<Regex> = OnceLock::new();
    static DATE_RE: OnceLock<Regex> = OnceLock::new();
    static IMG_RE: OnceLock<Regex> = OnceLock::new();
    static WRAP_URL_RE: OnceLock<Regex> = OnceLock::new();

    let item_re = ITEM_RE.get_or_init(|| Regex::new(r"(?is)<item>(.*?)</item>").unwrap());
    let title_re = TITLE_RE.get_or_init(|| Regex::new(r"(?is)<title>(.*?)</title>").unwrap());
    let link_re = LINK_RE.get_or_init(|| Regex::new(r"(?is)<link>(.*?)</link>").unwrap());
    let desc_re = DESC_RE.get_or_init(|| Regex::new(r"(?is)<description>(.*?)</description>").unwrap());
    let date_re = DATE_RE.get_or_init(|| Regex::new(r"(?is)<pubDate>(.*?)</pubDate>").unwrap());
    let img_re = IMG_RE.get_or_init(|| Regex::new(r"(?is)<News:Image[^>]*>(.*?)</News:Image>").unwrap());
    let wrap_url_re = WRAP_URL_RE.get_or_init(|| Regex::new(r"[?&]url=([^&]+)").unwrap());

    let mut out = Vec::new();
    for cap in item_re.captures_iter(xml) {
        let block = cap.get(1).map(|m| m.as_str()).unwrap_or("");
        let title = title_re
            .captures(block)
            .and_then(|c| c.get(1))
            .map(|m| strip_html(m.as_str()))
            .unwrap_or_default();
        let raw_link = link_re
            .captures(block)
            .and_then(|c| c.get(1))
            .map(|m| html_unescape(m.as_str().trim()))
            .unwrap_or_default();
        let article_url = wrap_url_re
            .captures(&raw_link)
            .and_then(|c| c.get(1))
            .map(|m| percent_decode(m.as_str()))
            .unwrap_or(raw_link);
        if article_url.is_empty() {
            continue;
        }
        let description = desc_re
            .captures(block)
            .and_then(|c| c.get(1))
            .map(|m| strip_html(m.as_str()))
            .unwrap_or_default();
        let pub_date = date_re
            .captures(block)
            .and_then(|c| c.get(1))
            .map(|m| strip_html(m.as_str()))
            .unwrap_or_default();
        let image_url = img_re
            .captures(block)
            .and_then(|c| c.get(1))
            .map(|m| html_unescape(m.as_str().trim()))
            .unwrap_or_default();

        out.push(BingRssItem {
            title,
            article_url,
            pub_date,
            description,
            image_url,
        });
    }
    out
}

/// Zero-Key Provider 7: Bing News RSS + Parallel Article OpenGraph Sniffer
pub fn query_bing_news_rss_and_sniff(
    query: &str,
    scope: &str,
    phase: &str,
    limit: usize,
    enable_sniff: bool,
) -> (Vec<ArticleEvidence>, Vec<MediaCandidate>) {
    let url = format!(
        "https://www.bing.com/news/search?q={}&format=rss",
        percent_encode(query)
    );
    let Ok(xml) = http_get_text(&url, &[], 10, Some(700_000)) else {
        return (Vec::new(), Vec::new());
    };
    let items = parse_bing_news_rss(&xml);

    let mut evs = Vec::new();
    let mut cands = Vec::new();
    let mut sniff_targets = Vec::new();

    for it in items.into_iter().take(limit.clamp(1, 6)) {
        if !it.image_url.is_empty() {
            if let Some(c) = mk_candidate(
                "bnr",
                query,
                scope,
                phase,
                "bing_news_rss",
                "photo",
                &it.title,
                &it.image_url,
                &it.article_url,
                &it.image_url,
                &it.description,
                0,
                0,
                0.0,
                &["news_rss", "evidence"],
            ) {
                cands.push(c);
            }
        }
        if enable_sniff && !is_blocked_page_domain(&it.article_url) && sniff_targets.len() < 3 {
            sniff_targets.push(it);
        } else {
            evs.push(ArticleEvidence {
                url: it.article_url.clone(),
                domain: extract_domain(&it.article_url),
                headline: it.title,
                published_date: it.pub_date,
                snippet: it.description,
                lead_image_url: it.image_url,
                extra_images: Vec::new(),
                video_urls: Vec::new(),
            });
        }
    }

    if enable_sniff && !sniff_targets.is_empty() {
        let results: Vec<(BingRssItem, Option<(ArticleEvidence, Vec<MediaCandidate>)>)> = thread::scope(|s| {
            let handles: Vec<_> = sniff_targets
                .into_iter()
                .map(|it| {
                    s.spawn(move || {
                        let res = sniff_webpage(&it.article_url, query, scope, phase, 8, 2).ok();
                        (it, res)
                    })
                })
                .collect();
            handles.into_iter().filter_map(|h| h.join().ok()).collect()
        });

        for (it, res) in results {
            match res {
                Some((mut ev, cs)) => {
                    if ev.headline.is_empty() {
                        ev.headline = it.title;
                    }
                    if ev.published_date.is_empty() {
                        ev.published_date = it.pub_date;
                    }
                    if ev.lead_image_url.is_empty() {
                        ev.lead_image_url = it.image_url;
                    }
                    evs.push(ev);
                    cands.extend(cs);
                }
                None => {
                    evs.push(ArticleEvidence {
                        url: it.article_url.clone(),
                        domain: extract_domain(&it.article_url),
                        headline: it.title,
                        published_date: it.pub_date,
                        snippet: it.description,
                        lead_image_url: it.image_url,
                        extra_images: Vec::new(),
                        video_urls: Vec::new(),
                    });
                }
            }
        }
    }

    (evs, cands)
}

/// Zero-Key Provider 8: YouTube Flat Metadata via yt-dlp with hard 12s timeout
pub fn query_youtube_meta(query: &str, scope: &str, phase: &str, limit: usize) -> Vec<MediaCandidate> {
    let yt_exe = if Path::new(r"F:\ai_movie_editor\.venv\Scripts\yt-dlp.exe").is_file() {
        r"F:\ai_movie_editor\.venv\Scripts\yt-dlp.exe"
    } else {
        "yt-dlp"
    };
    let mut cmd = Command::new(yt_exe);
    cmd.args([
        "--no-warnings",
        "--skip-download",
        "--flat-playlist",
        "--dump-json",
        &format!("ytsearch{}:{query}", limit.clamp(1, 5)),
    ]);
    let Ok(out) = run_command_with_timeout(&mut cmd, Duration::from_secs(12)) else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    let mut items = Vec::new();
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let vid_id = v.get("id").and_then(|x| x.as_str()).unwrap_or("");
        if vid_id.is_empty() {
            continue;
        }
        let url = format!("https://www.youtube.com/watch?v={vid_id}");
        let title = v.get("title").and_then(|x| x.as_str()).unwrap_or(vid_id);
        let dur = v.get("duration").and_then(|x| x.as_f64()).unwrap_or(0.0);
        let thumb = v.get("thumbnail").and_then(|t| t.as_str()).unwrap_or("");
        let desc = v.get("description").and_then(|x| x.as_str()).unwrap_or("");
        if let Some(c) = mk_candidate(
            "ytm",
            query,
            scope,
            phase,
            "youtube_meta",
            "video",
            title,
            &url,
            &url,
            thumb,
            desc,
            0,
            0,
            dur,
            &["youtube", "metadata"],
        ) {
            items.push(c);
        }
    }
    items
}

/// Optional Turbo Provider A: TMDB Official Backdrops & Actor Portraits (requires TMDB_API_KEY)
pub fn query_tmdb(query: &str, scope: &str, phase: &str, api_key: &str, limit: usize) -> Vec<MediaCandidate> {
    let url = format!(
        "https://api.themoviedb.org/3/search/multi?api_key={}&query={}",
        percent_encode(api_key),
        percent_encode(query)
    );
    let Ok(v) = http_get_json(&url, &[], 10) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let Some(results) = v.get("results").and_then(|r| r.as_array()) else {
        return out;
    };
    for r in results.iter().take(limit.clamp(1, 6)) {
        let title = r
            .get("title")
            .or_else(|| r.get("name"))
            .and_then(|x| x.as_str())
            .unwrap_or(query);
        let overview = r.get("overview").and_then(|x| x.as_str()).unwrap_or("");
        let img_path = r
            .get("backdrop_path")
            .and_then(|x| x.as_str())
            .or_else(|| r.get("profile_path").and_then(|x| x.as_str()))
            .or_else(|| r.get("poster_path").and_then(|x| x.as_str()));
        let Some(p) = img_path else { continue };
        let full = format!("https://image.tmdb.org/t/p/original{p}");
        if let Some(c) = mk_candidate(
            "tmdb",
            query,
            scope,
            phase,
            "tmdb",
            "photo",
            title,
            &full,
            "https://www.themoviedb.org/",
            &format!("https://image.tmdb.org/t/p/w780{p}"),
            overview,
            1920,
            1080,
            0.0,
            &["tmdb", "official_hd"],
        ) {
            out.push(c);
        }
    }
    out
}

/// Optional Turbo Provider B: Pexels Photos + Stock Videos (requires PEXELS_API_KEY)
pub fn query_pexels(query: &str, scope: &str, phase: &str, api_key: &str, limit: usize) -> Vec<MediaCandidate> {
    let mut out = Vec::new();
    let p_url = format!(
        "https://api.pexels.com/v1/search?query={}&per_page={}",
        percent_encode(query),
        limit.clamp(1, 5)
    );
    if let Ok(pv) = http_get_json(&p_url, &[("Authorization", api_key)], 10) {
        if let Some(photos) = pv.get("photos").and_then(|x| x.as_array()) {
            for ph in photos {
                let link = ph.pointer("/src/large2x").and_then(|x| x.as_str()).unwrap_or("");
                let page = ph.get("url").and_then(|x| x.as_str()).unwrap_or("");
                let alt = ph.get("alt").and_then(|x| x.as_str()).unwrap_or(query);
                let w = ph.get("width").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
                let h = ph.get("height").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
                if let Some(c) = mk_candidate(
                    "pxp",
                    query,
                    scope,
                    phase,
                    "pexels",
                    "photo",
                    alt,
                    link,
                    page,
                    link,
                    alt,
                    w,
                    h,
                    0.0,
                    &["pexels", "stock"],
                ) {
                    out.push(c);
                }
            }
        }
    }

    let v_url = format!(
        "https://api.pexels.com/videos/search?query={}&per_page={}",
        percent_encode(query),
        limit.clamp(1, 4)
    );
    if let Ok(vv) = http_get_json(&v_url, &[("Authorization", api_key)], 10) {
        if let Some(vids) = vv.get("videos").and_then(|x| x.as_array()) {
            for vd in vids {
                let Some(files) = vd.get("video_files").and_then(|f| f.as_array()) else {
                    continue;
                };
                let picked = files
                    .iter()
                    .find(|f| f.get("width").and_then(|w| w.as_u64()).unwrap_or(0) >= 720)
                    .or_else(|| files.first());
                let Some(pf) = picked else { continue };
                let link = pf.get("link").and_then(|l| l.as_str()).unwrap_or("");
                let thumb = vd.get("image").and_then(|i| i.as_str()).unwrap_or("");
                let page = vd.get("url").and_then(|u| u.as_str()).unwrap_or("");
                let dur = vd.get("duration").and_then(|d| d.as_f64()).unwrap_or(10.0);
                let w = pf.get("width").and_then(|x| x.as_u64()).unwrap_or(1280) as u32;
                let h = pf.get("height").and_then(|x| x.as_u64()).unwrap_or(720) as u32;
                if let Some(c) = mk_candidate(
                    "pxv",
                    query,
                    scope,
                    phase,
                    "pexels",
                    "video",
                    &format!("{query} stock b-roll"),
                    link,
                    page,
                    thumb,
                    "",
                    w,
                    h,
                    dur,
                    &["pexels", "stock"],
                ) {
                    out.push(c);
                }
            }
        }
    }
    out
}

/// Optional Turbo Provider C: Brave Image Search (requires BRAVE_API_KEY)
pub fn query_brave(query: &str, scope: &str, phase: &str, api_key: &str, limit: usize) -> Vec<MediaCandidate> {
    let url = format!(
        "https://api.search.brave.com/res/v1/images/search?q={}&count={}&safesearch=strict",
        percent_encode(query),
        limit.clamp(1, 10)
    );
    let Ok(v) = http_get_json(
        &url,
        &[("Accept", "application/json"), ("X-Subscription-Token", api_key)],
        10,
    ) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let Some(results) = v.get("results").and_then(|r| r.as_array()) else {
        return out;
    };
    for r in results {
        let img_url = r
            .pointer("/properties/url")
            .and_then(|x| x.as_str())
            .or_else(|| r.get("url").and_then(|x| x.as_str()))
            .unwrap_or("");
        let page_url = r.get("url").and_then(|x| x.as_str()).unwrap_or("");
        let title = r.get("title").and_then(|x| x.as_str()).unwrap_or(query);
        let thumb = r.pointer("/thumbnail/src").and_then(|x| x.as_str()).unwrap_or(img_url);
        let w = r.pointer("/properties/width").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
        let h = r.pointer("/properties/height").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
        if let Some(c) = mk_candidate(
            "brv",
            query,
            scope,
            phase,
            "brave_images",
            "photo",
            title,
            img_url,
            page_url,
            thumb,
            title,
            w,
            h,
            0.0,
            &["brave", "web_image"],
        ) {
            out.push(c);
        }
    }
    out
}

/// Optional Turbo Provider D: Self-hosted SearXNG JSON API (requires SEARXNG_URL)
pub fn query_searxng(query: &str, scope: &str, phase: &str, base_url: &str, limit: usize) -> Vec<MediaCandidate> {
    let base = base_url.trim_end_matches('/');
    let url = format!(
        "{base}/search?q={}&format=json&categories=images",
        percent_encode(query)
    );
    let Ok(v) = http_get_json(&url, &[], 10) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let Some(results) = v.get("results").and_then(|r| r.as_array()) else {
        return out;
    };
    for r in results.iter().take(limit.clamp(1, 10)) {
        let img_url = r.get("img_src").and_then(|x| x.as_str()).unwrap_or("");
        if img_url.is_empty() {
            continue;
        }
        let page_url = r.get("url").and_then(|x| x.as_str()).unwrap_or(img_url);
        let title = r.get("title").and_then(|x| x.as_str()).unwrap_or(query);
        let thumb = r.get("thumbnail_src").and_then(|x| x.as_str()).unwrap_or(img_url);
        if let Some(c) = mk_candidate(
            "sx",
            query,
            scope,
            phase,
            "searxng",
            "photo",
            title,
            img_url,
            page_url,
            thumb,
            title,
            0,
            0,
            0.0,
            &["searxng", "meta_search"],
        ) {
            out.push(c);
        }
    }
    out
}

/// Optional Turbo Provider E: YouTube Data API v3 (requires YOUTUBE_API_KEY)
pub fn query_youtube_api(query: &str, scope: &str, phase: &str, api_key: &str, limit: usize) -> Vec<MediaCandidate> {
    let url = format!(
        "https://www.googleapis.com/youtube/v3/search?part=snippet&type=video&maxResults={}&q={}&key={}",
        limit.clamp(1, 6),
        percent_encode(query),
        percent_encode(api_key)
    );
    let Ok(v) = http_get_json(&url, &[], 10) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let Some(items) = v.get("items").and_then(|r| r.as_array()) else {
        return out;
    };
    for it in items {
        let Some(vid_id) = it.pointer("/id/videoId").and_then(|x| x.as_str()) else {
            continue;
        };
        let watch_url = format!("https://www.youtube.com/watch?v={vid_id}");
        let title = it.pointer("/snippet/title").and_then(|x| x.as_str()).unwrap_or(query);
        let desc = it.pointer("/snippet/description").and_then(|x| x.as_str()).unwrap_or("");
        let thumb = it
            .pointer("/snippet/thumbnails/high/url")
            .and_then(|x| x.as_str())
            .unwrap_or("");
        if let Some(c) = mk_candidate(
            "yta",
            query,
            scope,
            phase,
            "youtube_api",
            "video",
            title,
            &watch_url,
            &watch_url,
            thumb,
            desc,
            0,
            0,
            0.0,
            &["youtube", "api_v3"],
        ) {
            out.push(c);
        }
    }
    out
}
