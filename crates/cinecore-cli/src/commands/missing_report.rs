use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    solved: PathBuf,
    #[arg(long)]
    vault: PathBuf,
    #[arg(long, default_value_t = 0.085)]
    siglip_threshold: f64,
    #[arg(long)]
    out_md: Option<PathBuf>,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        solved,
        vault: _,
        siglip_threshold,
        out_md,
    } = args;
    let tl = SolvedTimeline::load(&solved)?;
    let (weak_cnt, md) = build_missing_checklist_md(&tl, siglip_threshold, &HashMap::new());
    if let Some(p) = out_md {
        if let Some(par) = p.parent() {
            if !par.as_os_str().is_empty() {
                std::fs::create_dir_all(par)?;
            }
        }
        std::fs::write(&p, &md)?;
        println!(
            "Missing-Source Report ({} beat(s) < {:.3}) -> {}",
            weak_cnt,
            siglip_threshold,
            p.display()
        );
    } else {
        println!("{md}");
    }
    Ok(())
}
