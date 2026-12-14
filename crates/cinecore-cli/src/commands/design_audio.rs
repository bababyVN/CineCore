use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    solved: PathBuf,
    #[arg(long)]
    vault: PathBuf,
    #[arg(long)]
    cartridge: Option<PathBuf>,
    #[arg(long)]
    plugin: Option<String>,
    #[arg(long, default_value = "plugins")]
    plugins_dir: PathBuf,
    #[arg(long)]
    prosody: Option<PathBuf>,
    #[arg(long)]
    sfx_dir: Option<PathBuf>,
    #[arg(long)]
    out: PathBuf,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        solved,
        vault,
        cartridge,
        plugin,
        plugins_dir,
        prosody,
        sfx_dir,
        out,
    } = args;
    let tl = SolvedTimeline::load(&solved)?;
    let vs = VaultStore::load(&vault)?;
    let spec = resolve_cartridge_or_plugin(cartridge, plugin, &plugins_dir)?;
    let prof = match prosody {
        Some(p) => Some(VoiceProsodyProfile::load(&p)?),
        None => None,
    };
    if let Some(sd) = sfx_dir {
        let _ = ensure_sfx_pack(&sd)?;
    }
    let plan = build_sound_design_plan(&tl, &vs, &spec, prof.as_ref());
    plan.save(&out)?;
    println!(
                "Sound Design Plan [{}]: duration={:.2}s | bgm_segs={} | music_drops={} | A3_micro_sfx={} | A4_impact_risers={} | sfx_per_min={:.2} | ambience_vol={:.2} -> {}",
                plan.project_name,
                plan.stats.total_duration_ms as f64 / 1000.0,
                plan.stats.bgm_segments,
                plan.stats.music_drops,
                plan.stats.a3_micro_sfx,
                plan.stats.a4_impact_risers,
                plan.stats.sfx_per_minute,
                plan.ambience_volume,
                out.display()
            );
    Ok(())
}
