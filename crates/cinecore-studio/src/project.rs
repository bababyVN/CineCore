//! Portable local project layout. Paths in media metadata are never read during planning.
use super::*;
use anyhow::{bail, Context};
use serde::de::DeserializeOwned;
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

fn unregistered_video_files(root: &Path, brief: &StudioBrief) -> Vec<String> {
    const VIDEO_EXTENSIONS: &[&str] = &[
        "mp4", "mov", "mkv", "webm", "m4v", "avi", "ogv", "mpg", "mpeg",
    ];
    fn collect(dir: &Path, root: &Path, out: &mut Vec<String>, registered: &BTreeSet<PathBuf>) {
        if dir.is_symlink() || !dir.canonicalize().is_ok_and(|p| p == dir) {
            return;
        }
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_symlink() {
                continue;
            }
            if path.is_dir() {
                collect(&path, root, out, registered);
                continue;
            }
            if !path.is_file() {
                continue;
            }
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let extension = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let is_video = VIDEO_EXTENSIONS.iter().any(|e| extension == *e)
                || VIDEO_EXTENSIONS
                    .iter()
                    .any(|e| name.ends_with(&format!(".{e}.partial")))
                || VIDEO_EXTENSIONS
                    .iter()
                    .any(|e| name.ends_with(&format!(".{e}.part")))
                || VIDEO_EXTENSIONS
                    .iter()
                    .any(|e| name.ends_with(&format!(".{e}.tmp")));
            if is_video && !registered.contains(&path) {
                let relative = path
                    .strip_prefix(root)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .to_string();
                out.push(relative);
            }
        }
    }
    let root = root.canonicalize().unwrap_or_else(|_| root.to_owned());
    let media = root.join("media");
    let registered = brief.sources.values().filter(|s| !s.sha256.is_empty())
        .map(|s| {
            let path = Path::new(&s.uri);
            #[cfg(windows)]
            if path.is_absolute() && !s.uri.starts_with(r"\\?\") {
                return PathBuf::from(format!(r"\\?\{}", s.uri.replace('/', "\\")));
            }
            root.join(path)
        }).collect();
    let mut files = Vec::new();
    collect(&media, &root, &mut files, &registered);
    files.sort();
    files
}

fn apply_project_preflight(root: &Path, brief: &StudioBrief, mut plan: Plan) -> Plan {
    let files = unregistered_video_files(root, brief);
    if !files.is_empty() {
        plan.report.status = Status::Block;
        plan.report.global_issues.push(format!(
            "unregistered_video_folder:found_{}_video_files_attach_with_studio_acquire",
            files.len()
        ));
        plan.report.questions.push(format!(
            "Project media contains {} video file(s), including nested or incomplete files, outside a registered footage batch. Run studio-acquire --local-dir on an authorized folder, inspect trims and replan. First files: {}",
            files.len(), files.iter().take(5).cloned().collect::<Vec<_>>().join(", ")
        ));
    }
    plan
}

fn read<T: DeserializeOwned>(path: &Path) -> Result<T> {
    ensure!(path.is_file(), "Missing {}", path.display());
    let raw = fs::read_to_string(path)?;
    serde_json::from_str(raw.trim_start_matches('\u{feff}'))
        .with_context(|| format!("Invalid {}", path.display()))
}

pub fn write_new(path: &Path, value: &impl Serialize) -> Result<()> {
    let mut bytes = serde_json::to_vec_pretty(value)?;
    bytes.push(b'\n');
    let mut f = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(path)
        .with_context(|| format!("Choose a new path: {}", path.display()))?;
    f.write_all(&bytes)?;
    Ok(())
}

pub struct Project {
    pub root: PathBuf,
    pub brief: StudioBrief,
    pub blueprint: DirectorBlueprint,
    pub vault: VaultStore,
    pub style: CartridgeSpec,
}

#[derive(serde::Deserialize)]
struct Receipt {
    schema: u8,
    sources: Vec<Acquired>,
}

#[derive(serde::Deserialize)]
struct Acquired {
    id: String,
    origin: String,
    sha256: String,
    candidate_id: Option<String>,
    beats: Vec<usize>,
    #[serde(default)]
    search: Vec<Lookup>,
}

#[derive(serde::Deserialize)]
struct Lookup {
    beat: usize,
    start_ms: u64,
    end_ms: u64,
    query_sha256: String,
}

impl Project {
    pub fn open(root: &Path) -> Result<Self> {
        let root = root.canonicalize()?;
        let mut brief: StudioBrief = read(&root.join("studio.json"))?;
        let blueprint = DirectorBlueprint::load(&root.join("blueprint.json"))?;
        let primary = root.join("vault/vault.json");
        let flat = root.join("vault.json");
        ensure!(
            !primary.exists() || !flat.exists(),
            "Ambiguous source vault. Keep the current vault in vault/vault.json or vault.json."
        );
        let mut vault = if primary.exists() {
            VaultStore::load(&primary)?
        } else if flat.exists() {
            VaultStore::load(&flat)?
        } else {
            VaultStore::default()
        };
        // Only read the explicitly attached batch JSON. Keep the existing
        // project vault untouched and leave all source bytes to Release.
        let mut queries: BTreeMap<String, BTreeSet<usize>> = BTreeMap::new();
        let mut hits = Vec::new();
        for folder in &brief.footage_batches {
            let relative = Path::new(folder);
            ensure!(
                !folder.trim().is_empty()
                    && relative
                        .components()
                        .all(|part| { matches!(part, std::path::Component::Normal(_)) }),
                "Use a project-relative footage batch directory: {folder}"
            );
            let file = |name: &str| -> Result<PathBuf> {
                let path = root
                    .join(relative)
                    .join(name)
                    .canonicalize()
                    .with_context(|| format!("Missing {folder}/{name}"))?;
                ensure!(
                    path.starts_with(&root),
                    "Footage batch outside project: {folder}"
                );
                Ok(path)
            };
            let bindings: BTreeMap<String, Source> = read(&file("bindings.json")?)?;
            let batch = VaultStore::load(&file("vault.json")?)?;
            if root.join(relative).join("receipt.json").exists() {
                let receipt: Receipt = read(&file("receipt.json")?)?;
                ensure!(receipt.schema == 1, "Unsupported receipt in {folder}");
                for row in receipt.sources {
                    let source = bindings.get(&row.id).context("Unbound acquisition receipt")?;
                    ensure!(source.sha256 == row.sha256 && source.origin == row.origin,
                        "Acquisition receipt does not match {} in {folder}", row.id);
                    if !source.online() {
                        continue;
                    }
                    let key = format!("{:x}", Sha256::digest(format!("video\n{}", row.origin)));
                    ensure!(row.candidate_id.as_deref() == Some(&key[..24]),
                        "Discovery origin changed in {folder}");
                    for hit in row.search {
                        ensure!(row.beats.contains(&hit.beat) && hit.start_ms < hit.end_ms
                            && hit.end_ms <= 14_400_000 && hit.query_sha256.len() == 64
                            && hit.query_sha256.bytes().all(|b| b.is_ascii_hexdigit()),
                            "Invalid lookup for {} in {folder}", row.id);
                        queries.entry(hit.query_sha256.clone()).or_default().insert(hit.beat);
                        hits.push((row.id.clone(), hit));
                    }
                }
            }
            ensure!(
                !batch.atoms.is_empty(),
                "No registered videos in {folder}. Inspect receipt.json"
            );
            // Planning must never resolve, open, copy or require the media files.
            // As with the main vault, Release checks the actual URI and hash.
            for atom in &batch.atoms {
                ensure!(
                    atom.kind == "video"
                        && bindings.get(&atom.source_id).is_some_and(|s| {
                            s.uri == atom.uri
                                && s.sha256.len() == 64
                                && s.sha256.bytes().all(|b| b.is_ascii_hexdigit())
                                && atom.source_id == format!("clip_{}", &s.sha256[..24])
                        }),
                    "Unbound video in {folder}: {}",
                    atom.atom_id
                );
            }
            for (id, source) in bindings {
                ensure!(
                    !brief.sources.contains_key(&id),
                    "Duplicate source {id} in {folder}. Attach each source once and edit its rights in bindings.json."
                );
                brief.sources.insert(id, source);
            }
            vault.atoms.extend(batch.atoms);
            vault.video_digests.extend(batch.video_digests);
        }
        for (id, hit) in hits {
            let unique = queries[&hit.query_sha256].len() == 1;
            *brief.sources.get_mut(&id).unwrap().searches.entry(hit.beat).or_default() |= unique;
        }
        let style = if root.join("style.toml").exists() {
            CartridgeSpec::load(&root.join("style.toml"))?
        } else {
            serde_json::from_value(
                json!({"name":"studio","show_section_titles":false,"show_lower_thirds":false,"dissolve_ms":600}),
            )?
        };
        Ok(Self {
            root,
            brief,
            blueprint,
            vault,
            style,
        })
    }
    pub fn plan(&self) -> Result<Plan> {
        Ok(apply_project_preflight(
            &self.root,
            &self.brief,
            plan(&self.brief, &self.blueprint, &self.vault, &self.style)?,
        ))
    }
    pub fn plan_at(&self, query_offset: usize) -> Result<Plan> {
        Ok(apply_project_preflight(
            &self.root,
            &self.brief,
            plan_at(
                &self.brief,
                &self.blueprint,
                &self.vault,
                &self.style,
                query_offset,
            )?,
        ))
    }
    pub fn check(&self, saved: Option<&Path>) -> Result<Plan> {
        let mut fresh = self.plan()?;
        if let Some(file) = saved {
            let prior: SolvedTimeline = read(file)?;
            if prior.studio != fresh.timeline.studio
                || fingerprint(&prior)? != fingerprint(&fresh.timeline)?
            {
                fresh.report.status = Status::Block;
                fresh
                    .report
                    .global_issues
                    .push("stale_or_modified_timeline:run_studio_plan_again".into());
            }
        }
        Ok(fresh)
    }
    pub fn write_plan(&self, result: &Plan, requested: Option<&Path>) -> Result<PathBuf> {
        let folder = if let Some(p) = requested {
            if let Some(parent) = p.parent().filter(|p| !p.as_os_str().is_empty()) {
                fs::create_dir_all(parent)?;
            }
            fs::create_dir(p).context("Choose a fresh plan directory")?;
            p.to_owned()
        } else {
            let base = self.root.join("studio-plans");
            fs::create_dir_all(&base)?;
            let name = &result.report.revision[..16];
            let mut num = 1;
            loop {
                let path = base.join(if num == 1 {
                    name.to_string()
                } else {
                    format!("{name}-{num}")
                });
                match fs::create_dir(&path) {
                    Ok(()) => break path,
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                        num += 1;
                    }
                    Err(e) => return Err(e.into()),
                }
            }
        };
        fs::create_dir(folder.join("beats"))?;
        let report = &result.report;
        write_new(&folder.join("solved.json"), &result.timeline)?;
        write_new(&folder.join("report.json"), report)?;
        write_new(&folder.join("editorial.json"), &result.editorial)?;
        write_new(&folder.join("summary.json"), &report.summary())?;
        write_new(
            &folder.join("search.json"),
            &hunt_queries(&report.discovery),
        )?;
        write_new(&folder.join("research.json"), &report.discovery)?;
        write_new(
            &folder.join("video-queries.json"),
            &report
                .discovery
                .iter()
                .filter(|q| q.kind == "video")
                .collect::<Vec<_>>(),
        )?;
        let (chapter_plan, source_budget) = research_handoff(report);
        write_new(&folder.join("chapter-plan.json"), &chapter_plan)?;
        write_new(&folder.join("minute-plan.json"), &json!({
            "schema":1, "revision":report.revision, "minutes":report.minutes,
            "next":"Resolve each beat in beats/<id>.json. Watch picture and listen across each join. For long cuts record minute_reviews in studio.json keyed by minute using cut, anchor_beat, turn, sound, bridge and by. Replan after edits."
        }))?;
        write_new(&folder.join("source-budget.json"), &source_budget)?;
        write_new(&folder.join("sound.json"), &report.score)?;
        write_new(&folder.join("credits.json"), &report.credits)?;
        write_new(
            &folder.join("graphics.json"),
            &report
                .decisions
                .iter()
                .filter_map(|d| d.graphic.as_ref())
                .collect::<Vec<_>>(),
        )?;
        let video_jobs: BTreeSet<_> = report
            .discovery
            .iter()
            .filter(|q| q.kind == "video")
            .map(|q| q.beat)
            .collect();
        write_new(
            &folder.join("queue.json"),
            &report
                .decisions
                .iter()
                .filter(|d| d.status != Status::Pass)
                .map(|d| {
                    json!({"beat":d.beat,"minute":d.start_ms/60000+1,"chapter_index":d.chapter_index,"chapter":d.chapter,
                "status":d.status,"issues":d.issues,"review":d.review,
                "video_query_planned":video_jobs.contains(&d.beat),
                "search_constrained":report.search_window.constrained_beats.contains(&d.beat),
                "next":d.next_step})
                })
                .collect::<Vec<_>>(),
        )?;
        for row in &report.decisions {
            write_new(&folder.join(format!("beats/{}.json", row.beat)), row)?;
        }
        // Written last. Incomplete handoffs cannot silently look finished.
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(folder.join("START.md"))?;
        f.write_all(include_bytes!("start.md"))?;
        Ok(folder)
    }
}

/// Use contiguous spans in narration order. The same authored number can
/// occur twice and a preamble can exist before the first numbered chapter.
fn research_handoff(report: &StudioReport) -> (Value, Value) {
    let window = &report.search_window;
    let mut by_beat = BTreeMap::new();
    let mut terms = BTreeSet::new();
    let mut planned = 0usize;
    for q in report.discovery.iter().filter(|q| q.kind == "video") {
        *by_beat.entry(q.beat).or_insert(0usize) += 1;
        terms.insert(q.text.as_str());
        planned += 1;
    }
    let mut chapters = vec![];
    let mut budgets = vec![];
    for group in report
        .decisions
        .chunk_by(|a, b| a.chapter_index == b.chapter_index)
    {
        let first = &group[0];
        let end = group.last().unwrap().end_ms;
        let named = !first.chapter_title.trim().is_empty();
        let title = if named {
            first.chapter_title.clone()
        } else {
            group
                .iter()
                .map(|d| d.narration.trim())
                .find(|s| !s.is_empty())
                .unwrap_or_default()
                .chars()
                .take(80)
                .collect()
        };
        let mut video_ms = 0;
        let mut origins = BTreeSet::new();
        let mut missing = vec![];
        let mut constrained = vec![];
        let mut on_page = vec![];
        let mut outside = vec![];
        let mut jobs = 0;
        for row in group {
            if let Some(c) = row
                .selected
                .as_ref()
                .filter(|c| c.picture == Some(Picture::Footage))
            {
                origins.insert(&c.provenance);
                video_ms += row.end_ms.saturating_sub(row.start_ms);
            }
            if row.status != Status::Pass {
                missing.push(row.beat);
            }
            if window.constrained_beats.contains(&row.beat) {
                constrained.push(row.beat);
            }
            if let Some(count) = by_beat.get(&row.beat) {
                jobs += count;
                on_page.push(row.beat);
            } else if window.searchable_video_beats.contains(&row.beat) {
                outside.push(row.beat);
            }
        }
        chapters.push(json!({
            "chapter_index":first.chapter_index, "chapter":first.chapter,
            "title":title, "title_source":if named { "heading" } else { "opening_excerpt" },
            "start_ms":first.start_ms, "end_ms":end, "duration_ms":end.saturating_sub(first.start_ms),
            "first_beat":first.beat, "last_beat":group.last().unwrap().beat,
            "beats":group.iter().map(|row|row.beat).collect::<Vec<_>>(),
            "selected_video_ms":video_ms, "distinct_selected_video_origins":origins.len(),
            "video_query_count":jobs, "video_query_beats":on_page,
            "searchable_beats_outside_page":outside, "constrained_beats":constrained,
            "missing_beats":missing,
        }));
        budgets.push(json!({
            "chapter_index":first.chapter_index,"chapter":first.chapter,
            "searchable_video_beats":outside.len()+on_page.len(),
            "beats_on_page":on_page.len(),"video_queries_on_page":jobs,
            "constrained_beats":constrained.len(),
        }));
    }
    let map = json!({
        "schema":1, "revision":report.revision, "chapters":chapters,
        "note":"Use chapter_index for sequence order. Opening excerpts are local prompts, never automatic titles or permission to switch genre."
    });
    let timeline_ms = report.decisions.last().map(|row| row.end_ms).unwrap_or(0);
    let finished_minutes = timeline_ms as f64 / 60_000.0;
    let candidate_target = ((finished_minutes * 500.0).ceil() as usize).max(500);
    let budget = json!({
        "schema":1, "revision":report.revision, "mode":report.mode,
        "max_query_jobs":window.max_queries, "query_budget":window.query_budget,
        "mode_queries_per_minute":report.mode_policy.max_web_queries,
        "initial_web_requests_per_active_minute":24,
        "default_web_requests_per_active_minute":100,
        "max_web_requests_per_call":5000,
        "query_offset":window.offset, "next_query_offset":window.next_offset,
        "total_jobs":window.total_jobs, "total_query_jobs":window.total_jobs, "total_video_jobs":window.total_video_jobs,
        "planned_jobs":report.discovery.len(), "planned_video_queries":planned,
        "distinct_video_terms":terms.len(), "chapters":budgets,
        "default_batch_size":32, "video_batches":planned.div_ceil(32),
        "finished_minutes":finished_minutes,
        "candidate_target":candidate_target,
        "candidate_target_formula":"500 distinct candidate URLs per finished minute",
        // Planning has not contacted a provider. Make that state explicit so
        // an agent cannot mistake a query plan for completed research.
        "candidate_target_met":false,
        "candidate_gap":candidate_target,
        "discovery_pool_urls":0,
        "research_passes":report.mode_policy.research_passes,
        "metadata_requests_executed":0, "clips_acquired_by_planner":0,
        "next":"Review terms locally and preserve timing. Use studio-discover --sweep on approved terms. Check minutes_needing_search, then resume pending work, use other sources or change weak terms. Use studio-plan --query-offset only for another page of this revision."
    });
    (map, budget)
}

/// Only obtainable by rebuilding the plan and comparing the actual serialized edit.
pub struct Release {
    plan: Plan,
    project: Project,
    files: BTreeMap<String, PathBuf>,
}
impl Release {
    pub fn authorize(root: &Path, solved: &Path) -> Result<Self> {
        let project = Project::open(root)?;
        let plan = project.check(Some(solved))?;
        ensure!(
            plan.report.status == Status::Pass,
            "Studio export blocked: {}",
            plan.report.summary()
        );
        let mut files = BTreeMap::new();
        let mut inspect = |uri: &str, expected: &str| -> Result<()> {
            ensure!(
                !uri.trim().is_empty()
                    && !uri.contains("://")
                    && !uri.starts_with(r"\\")
                    && !uri.starts_with("//"),
                "Materialize the approved source locally before export"
            );
            ensure!(
                !expected.is_empty(),
                "Missing reviewed SHA-256 for {uri}. Record a digest before approval and replan."
            );
            let p = project
                .root
                .join(uri)
                .canonicalize()
                .with_context(|| format!("Missing local source {uri}"))?;
            ensure!(p.is_file(), "Expected a regular file: {uri}");
            {
                ensure!(
                    expected.len() == 64 && expected.bytes().all(|b| b.is_ascii_hexdigit()),
                    "Invalid asset SHA-256"
                );
                let mut file = fs::File::open(&p)?;
                let mut hash = Sha256::new();
                let mut buf = [0; 65536];
                loop {
                    let n = file.read(&mut buf)?;
                    if n == 0 {
                        break;
                    }
                    hash.update(&buf[..n]);
                }
                ensure!(
                    format!("{:x}", hash.finalize()).eq_ignore_ascii_case(expected),
                    "Asset changed: {uri}"
                );
            }
            files.insert(uri.into(), p);
            Ok(())
        };
        let mut seen = BTreeSet::new();
        for row in &plan.report.decisions {
            if let Some(pick) = &row.selected {
                let s = &project.brief.sources[&pick.source];
                if seen.insert(pick.source.clone()) {
                    inspect(&s.uri, &s.sha256)?;
                }
            } else if row.graphic.is_none() {
                bail!("Unresolved beat {}", row.beat);
            }
        }
        if let Some(v) = &project.brief.voice {
            inspect(&v.source.uri, &v.source.sha256)?;
        }
        let mut audio = BTreeSet::new();
        for cue in &plan.report.score.cues {
            if audio.insert((&cue.path, &cue.sha256)) {
                inspect(&cue.path, &cue.sha256)?;
            }
        }
        Ok(Self {
            plan,
            project,
            files,
        })
    }
    pub fn source_origin_ms(&self, pick: &Candidate) -> Result<u64> {
        Ok(self
            .project
            .vault
            .atoms
            .get(pick.index)
            .filter(|a| a.atom_id == pick.atom && a.source_id == pick.source)
            .context("Source origin no longer matches reviewed take")?
            .source_origin_ms)
    }
    pub fn report(&self) -> &StudioReport {
        &self.plan.report
    }
    pub fn style(&self) -> &CartridgeSpec {
        &self.project.style
    }
    pub fn brief(&self) -> &StudioBrief {
        &self.project.brief
    }
    pub fn resolve(&self, uri: &str) -> Result<String> {
        Ok(self
            .files
            .get(uri)
            .context("Unknown release asset")?
            .to_string_lossy()
            .trim_start_matches(r"\\?\")
            .to_owned())
    }
    pub fn timeline(&self) -> Result<SolvedTimeline> {
        let mut tl = self.plan.timeline.clone();
        if !tl.voice_path.is_empty() {
            tl.voice_path = self.resolve(&tl.voice_path)?;
        }
        Ok(tl)
    }
    pub fn vault(&self, rendered: &BTreeMap<usize, String>) -> Result<VaultStore> {
        let mut out = VaultStore {
            topic: self.project.vault.topic.clone(),
            model_id: self.project.vault.model_id.clone(),
            ..Default::default()
        };
        for (sn, d) in self
            .plan
            .timeline
            .nodes
            .iter()
            .zip(&self.plan.report.decisions)
        {
            let a = if let Some(chosen) = &d.selected {
                let mut a = self.project.vault.atoms[chosen.index].clone();
                a.uri = self.resolve(&a.uri)?;
                a
            } else {
                card_atom(
                    &sn.node,
                    rendered
                        .get(&d.beat)
                        .context("A cited graphic is not rendered yet")?,
                )
            };
            out.atoms.push(a);
        }
        Ok(out)
    }
}

/// If the user invokes an older CLI workflow inside a Studio project, never
/// silently treat an unbound solver output or a copied plan as a regular draft.
pub fn guard_legacy(path: &Path) -> Result<()> {
    let abs = path.canonicalize().unwrap_or_else(|_| path.to_owned());
    ensure!(
        !abs.ancestors()
            .skip(1)
            .any(|p| p.join("studio.json").is_file()
                || p.file_name().is_some_and(|s| s == "studio-plans")),
        "This is a Studio project. Use studio-plan, studio-check and studio-export."
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn preflight_finds_nested_and_incomplete_media() {
        let id = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let root = std::env::temp_dir().join(format!("cinecore_preflight_{id}"));
        let nested = root.join("media").join("nested");
        fs::create_dir_all(&nested).expect("media directory");
        for name in [
            "clip.mp4",
            "download.mp4.partial",
            "capture.mov.part",
            "notes.txt",
        ] {
            fs::File::create(nested.join(name)).expect("fixture file");
        }
        let found = unregistered_video_files(&root, &StudioBrief::default());
        assert_eq!(found.len(), 3);
        assert!(found.iter().any(|p| p.ends_with("clip.mp4")));
        assert!(found.iter().any(|p| p.ends_with("download.mp4.partial")));
        assert!(found.iter().any(|p| p.ends_with("capture.mov.part")));
        let _ = fs::remove_dir_all(root);
    }
}
