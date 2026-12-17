//! Portable local project layout. Paths in media metadata are never read during planning.
use super::*;
use anyhow::{bail, Context};
use serde::de::DeserializeOwned;
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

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

impl Project {
    pub fn open(root: &Path) -> Result<Self> {
        let root = root.canonicalize()?;
        let brief: StudioBrief = read(&root.join("studio.json"))?;
        let blueprint = DirectorBlueprint::load(&root.join("blueprint.json"))?;
        let primary = root.join("vault/vault.json");
        let flat = root.join("vault.json");
        ensure!(
            !primary.exists() || !flat.exists(),
            "Ambiguous source vault. Keep the current vault in vault/vault.json or vault.json."
        );
        let vault = if primary.exists() {
            VaultStore::load(&primary)?
        } else if flat.exists() {
            VaultStore::load(&flat)?
        } else {
            VaultStore::default()
        };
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
        plan(&self.brief, &self.blueprint, &self.vault, &self.style)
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
        write_new(&folder.join("queue.json"),&report.decisions.iter().filter(|d|d.status!=Status::Pass)
            .map(|d|json!({"beat":d.beat,"status":d.status,"issues":d.issues,"review":d.review,"next":d.next_step})).collect::<Vec<_>>())?;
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
