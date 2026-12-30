//! Install a self-contained operator skill, separate from the developer checkout.
use super::*;
use anyhow::{ensure, Context};
use clap::{CommandFactory, FromArgMatches};
use serde_json::json;
use std::fs;

const SKILL: &str = include_str!("../../../../skills/cinecore-studio/SKILL.md");
const INTERFACE: &str = include_str!("../../../../skills/cinecore-studio/agents/openai.yaml");
const NAME: &str = "cinecore-studio";

#[derive(clap::Args)]
pub(super) struct Install {
    /// Host to install for. No global PATH or host configuration is modified.
    #[arg(long, default_value="codex", value_parser=["codex","antigravity","claude"])]
    client: String,
    /// Alternate skills parent folder. The skill is placed in its cinecore-studio subfolder.
    #[arg(long)]
    skills_dir: Option<PathBuf>,
    /// Bind a full install to its private Python environment and model cache.
    #[arg(long)]
    runtime_root: Option<PathBuf>,
}

const RUNTIME: &str = "scripts/runtime-root.json";
const PYTHON: &str = if cfg!(windows) { ".studio-venv/Scripts/python.exe" } else { ".studio-venv/bin/python" };

fn parent(client: &str) -> Result<PathBuf> {
    if let Some(key) = match client {
        "codex" => Some("CODEX_HOME"),
        "claude" => Some("CLAUDE_CONFIG_DIR"),
        _ => None,
    } {
        if let Some(home) = std::env::var_os(key).filter(|h| !h.is_empty()) {
            return Ok(PathBuf::from(home).join("skills"));
        }
    }
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .context("Specify --skills-dir for this host")?;
    Ok(PathBuf::from(home).join(match client {
        "antigravity" => ".gemini/config/skills",
        "claude" => ".claude/skills",
        _ => ".codex/skills",
    }))
}

pub(super) fn install(args: Install) -> Result<()> {
    let base = match args.skills_dir {
        Some(dir) => dir,
        None => parent(&args.client)?,
    };
    let base = std::path::absolute(base)?;
    let root = base.join(NAME);
    let program = format!("scripts/{NAME}{}", std::env::consts::EXE_SUFFIX);
    let exe = std::env::current_exe()?;
    let bytes = fs::read(&exe)?;
    let mut files = vec![
        (program.as_str(), bytes.as_slice()),
        ("agents/openai.yaml", INTERFACE.as_bytes()),
        ("SKILL.md", SKILL.as_bytes()),
    ];
    let runtime;
    if let Some(dir) = args.runtime_root {
        ensure!(dir.is_absolute() && dir.join(PYTHON).is_file(), "Missing full Studio runtime");
        runtime = serde_json::to_vec(&dir)?;
        files.push((RUNTIME, runtime.as_slice()));
    }
    let state = if root.try_exists()? {
        let dest = root.join(&program);
        let canonical = base.canonicalize()?.join(NAME);
        ensure!(root.canonicalize()? == canonical
            && root.join("scripts").canonicalize()? == canonical.join("scripts")
            && root.join("agents").canonicalize()? == canonical.join("agents")
            && files.iter().all(|(name,_)| {
                let f=root.join(name);
                f.is_file() && !f.is_symlink()
            })
            && files.iter().skip(1).all(|(file,data)| fs::read(root.join(file)).is_ok_and(|b| b == *data)),
            "Existing skill differs or points elsewhere. Preserved {}. Choose a fresh --skills-dir or back up the skill before upgrading.",root.display());
        if fs::read(&dest)? == bytes {
            "unchanged"
        } else {
            // Never truncate the live executable. Windows can reject a
            // replacement while the previous MCP process is still running.
            let temp = root.join("scripts").join(format!(
                ".update-{}{}",
                uuid::Uuid::new_v4(),
                std::env::consts::EXE_SUFFIX
            ));
            let replace = || -> Result<()> {
                fs::copy(&exe, &temp)?;
                ensure!(
                    fs::read(&temp)? == bytes,
                    "Could not verify the new Studio binary"
                );
                fs::rename(&temp, &dest)
                    .context("Close the active CineCore MCP connection before upgrading")?;
                Ok(())
            };
            if let Err(error) = replace() {
                let _ = fs::remove_file(&temp);
                return Err(error);
            }
            "updated"
        }
    } else {
        fs::create_dir_all(&base)?;
        let temp = base.join(format!(".cinecore-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&temp)?;
        let staged = || -> Result<()> {
            for &(name, data) in &files {
                let dest = temp.join(name);
                fs::create_dir_all(dest.parent().unwrap())?;
                fs::write(&dest, data)?;
                if name == program {
                    fs::set_permissions(&dest, fs::metadata(&exe)?.permissions())?;
                }
                ensure!(fs::read(&dest)? == data, "Could not verify {name}");
            }
            let probe = Command::new(temp.join(&program))
                .arg("studio-guide")
                .current_dir(&temp)
                .output()?;
            ensure!(
                probe.status.success()
                    && serde_json::from_slice::<serde_json::Value>(&probe.stdout)
                        .is_ok_and(|v| v["schema"] == 1 && v["planning_is_offline"] == true),
                "Studio guide could not start. Check the operating system and architecture."
            );
            ensure!(!root.try_exists()?, "Existing skill preserved");
            fs::rename(&temp, &root)?;
            Ok(())
        };
        if let Err(err) = staged() {
            // Only remove the known files from this invocation's staging directory.
            for (name, _) in files {
                let _ = fs::remove_file(temp.join(name));
            }
            for name in ["scripts", "agents", ""] {
                let _ = fs::remove_dir(temp.join(name));
            }
            return Err(err);
        }
        "installed"
    };
    let bin = root
        .join("scripts")
        .join(format!("{NAME}{}", std::env::consts::EXE_SUFFIX));
    println!(
        "{}",
        json!({
            "schema":1,"status":state,"version":env!("CARGO_PKG_VERSION"),
            "client":args.client,"skill":root,"entrypoint":root.join("SKILL.md"),
            "executable":bin,"source_checkout_required":false,"client_config_changed":false,
            "optional_mcp":{"command":bin,"args":["studio-mcp"]},
                "next":"Reload skills or open a new agent session. Use $cinecore-studio with the movie folder."
        })
    );
    Ok(())
}

pub(super) fn installed_root() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    if exe.file_stem()?.to_str()? != NAME {
        return None;
    }
    let dir = exe.parent()?;
    Some(if dir.file_name().is_some_and(|name| name == "scripts") {
        dir.parent()?.to_owned()
    } else {
        dir.to_owned()
    })
}

fn allowed(name: &str) -> bool {
    matches!(
        name,
        "doctor"
            | "studio-start"
            | "studio-guide"
            | "studio-genres"
            | "studio-modes"
            | "studio-index"
            | "studio-discover"
            | "studio-acquire"
            | "studio-find"
            | "studio-voice"
            | "studio-route"
            | "media-index"
            | "audio-strategy"
            | "factory-intake"
            | "production-mix"
            | "cinematic-score"
            | "audio-audit"
            | "sound-editorial"
            | "sound-critic"
            | "sound-reel-bridge"
            | "audio-review-packet"
            | "creative-layers"
            | "quality-loop"
            | "reference-compare"
            | "studio-reel"
            | "studio-init"
            | "studio-plan"
            | "studio-check"
            | "studio-export"
            | "inspect-clip"
            | "studio-mcp"
    )
}

// Resolve the nearest existing ancestor so a new output path under a symlink
// cannot redirect Studio into the skill or a CineCore source checkout.
fn resolved(path: &Path) -> Result<PathBuf> {
    let absolute = std::path::absolute(path)?;
    ensure!(
        !absolute
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir)),
        "Use a normalized path without parent traversal: {}",
        path.display()
    );
    for p in absolute.ancestors() {
        if p.try_exists()? {
            return Ok(p.canonicalize()?.join(absolute.strip_prefix(p)?));
        }
        ensure!(!p.is_symlink(), "Unresolved symlink: {}", p.display());
    }
    bail!("Cannot resolve {}", path.display())
}

fn check_path(path: &Path, root: &Path, workspace: Option<&Path>) -> Result<()> {
    let target = resolved(path)?;
    ensure!(
        !target.starts_with(root),
        "The installed skill is read-only. Choose a film project outside it."
    );
    if let Some(space) = workspace {
        ensure!(
            target.starts_with(space),
            "Path outside the MCP project workspace: {}",
            path.display()
        );
    }
    for dir in target.ancestors() {
        ensure!(
            !(dir.join("Cargo.toml").is_file() && dir.join("crates/cinecore-ir").is_dir())
                && !dir
                    .join("scripts")
                    .join(format!("{NAME}{}", std::env::consts::EXE_SUFFIX))
                    .is_file(),
            "Choose a movie folder outside the CineCore code and installed skill."
        );
    }
    Ok(())
}

fn guard(name: &str, args: &clap::ArgMatches, root: &Path) -> Result<()> {
    let space = std::env::var_os("CINECORE_PROJECT_ROOT").map(PathBuf::from);
    let workspace = space.as_deref().map(resolved).transpose()?;
    for field in [
        "project_dir",
        "workspace",
        "out_dir",
        "out",
        "catalog",
        "drafts_root",
        "plan",
        "input",
        "srt",
        "local_dir",
        "discovery",
        "receipt",
        "picks",
        "report",
        "resume",
        "solved",
        "word_clock",
        "audition",
        "sample_dir",
        "manifest",
        "bed",
        "mix_report",
        "reference",
        "candidate",
        "out_json",
    ] {
        if let Ok(Some(path)) = args.try_get_one::<PathBuf>(field) {
            check_path(path, root, workspace.as_deref())?;
            if field == "project_dir" {
                for item in [
                    "studio.json",
                    "blueprint.json",
                    "studio-plans",
                    "vault/vault.json",
                    "vault.json",
                    "style.toml",
                ] {
                    check_path(&path.join(item), root, workspace.as_deref())?;
                }
            }
            if matches!(field, "out" | "catalog") {
                let ext = path
                    .extension()
                    .and_then(|x| x.to_str())
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                ensure!(match (name,field) {
                    (_,"catalog")=>matches!(ext.as_str(),"sqlite"|"sqlite3"|"db"),
                    ("inspect-clip",_)=>matches!(ext.as_str(),"jpg"|"jpeg"|"png"),
                    ("production-mix",_)|("cinematic-score",_)|("quality-loop",_)=>ext=="wav",
                    ("audio-review-packet",_)=>ext.is_empty(),
                    _=>ext=="json",
                },"Use a project data file of the expected type (JSON, SQLite or inspection image).");
            }
        }
    }
    Ok(())
}

pub(super) fn parse() -> Result<Cli> {
    let root = match installed_root() {
        Some(path) => path,
        None if std::env::var_os("CINECORE_OPERATOR_SESSION").is_some() => std::env::current_exe()?
            .parent()
            .context("Missing executable parent")?
            .to_path_buf(),
        None => return Ok(Cli::parse()),
    };
    // Ignore development checkout settings inherited from the launching shell.
    std::env::set_var("CINECORE_HOME", &root);
    std::env::set_var("CINECORE_ALLOW_CLOUD_AI", "0");
    let binding = root.join(RUNTIME);
    if binding.try_exists()? {
        ensure!(binding.is_file() && !binding.is_symlink() && binding.metadata()?.len() < 131072,
                "Invalid Studio runtime binding");
        let dir: PathBuf = serde_json::from_slice(&fs::read(binding)?)?;
        ensure!(dir.is_absolute(), "Expected an absolute Studio runtime path");
        std::env::set_var("CINECORE_PYTHON", dir.join(PYTHON));
        std::env::set_var("HF_HOME", dir.join(".local/models/huggingface"));
        std::env::set_var("TRANSFORMERS_CACHE", dir.join(".local/models/huggingface"));
        std::env::set_var("HF_HUB_CACHE", dir.join(".local/models/huggingface/hub"));
        if std::env::var_os("CINECORE_SFX_MANIFEST").is_none() {
            std::env::set_var("CINECORE_SFX_MANIFEST", dir.join("assets/sfx/manifest.json"));
        }
    }
    for variable in [
        "CINECORE_WORKERS_DIR",
        "CINECORE_ANALYZER",
        "CINECORE_HUNTER",
        "CINECORE_BIN",
    ] {
        std::env::remove_var(variable);
    }
    let app = Cli::command()
        .name(NAME)
        .about("CineCore Studio operator. Start with studio-guide or studio-start.")
        .disable_help_subcommand(true)
        .mut_subcommands(|sub| {
            if allowed(sub.get_name()) {
                sub
            } else {
                sub.hide(true)
            }
        });
    let matches = app.get_matches();
    if let Some((name, args)) = matches.subcommand() {
        ensure!(
            allowed(name),
            "This command is not available in the Studio skill. Use studio-guide."
        );
        guard(name, args, &root.canonicalize()?)?;
    }
    Ok(Cli::from_arg_matches(&matches)?)
}

#[derive(clap::Args)]
pub(super) struct Mcp {
    /// Optional existing movie folder. Restricts explicit tool paths to this folder.
    #[arg(long)]
    workspace: Option<PathBuf>,
    /// plan exposes offline metadata only. No legacy tools in either profile.
    #[arg(long, default_value="studio", value_parser=["plan","studio"])]
    profile: String,
}

pub(super) fn mcp(args: Mcp) -> Result<()> {
    let js = concat!(
        include_str!("../../../../mcp/studio.mjs"),
        "\n",
        include_str!("../../../../mcp/portable.mjs")
    );
    // Static program text only. RPC data is read via stdin and validated
    // against the same typed catalog as the checkout server.
    let mut cmd = Command::new("node");
    cmd.args(["--input-type=module", "--eval", js])
        .env("CINECORE_OPERATOR_SESSION", "1")
        .env("CINECORE_PYTHON", python_gpu_exe())
        .env("CINECORE_OPERATOR_BIN", std::env::current_exe()?)
        .env("CINECORE_OPERATOR_VERSION", env!("CARGO_PKG_VERSION"))
        .env("CINECORE_MCP_MODE", args.profile)
        .env("CINECORE_ALLOW_CLOUD_AI", "0")
        .env_remove("NODE_OPTIONS")
        .env_remove("NODE_PATH")
        .env_remove("OPENAI_API_KEY")
        .env_remove("GEMINI_API_KEY");
    if let Some(path) = args.workspace {
        ensure!(path.is_dir(), "Choose an existing movie workspace");
        let root = path.canonicalize()?;
        // Python resolves ordinary input paths without Rust's Windows verbatim prefix.
        // Use the ordinary spelling only when it resolves to the same workspace.
        #[cfg(windows)]
        let root = root.to_str()
            .and_then(|s| s.strip_prefix(r"\\?\"))
            .map(|s| match s.strip_prefix(r"UNC\") {
                Some(share) => PathBuf::from(format!(r"\\{share}")),
                None => PathBuf::from(s),
            })
            .filter(|p| p.is_absolute() && p.canonicalize().is_ok_and(|v| v == root))
            .unwrap_or(root);
        cmd.env("CINECORE_PROJECT_ROOT", &root).current_dir(&root);
    }
    let status = cmd.status().context(
        "The optional Studio MCP server needs Node.js 18+. The skill CLI works without Node.",
    )?;
    ensure!(status.success(), "Studio MCP stopped with {status}");
    Ok(())
}
