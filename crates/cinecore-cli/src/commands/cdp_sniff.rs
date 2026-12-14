use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    url: String,
    #[arg(long, default_value_t = 12)]
    timeout: u64,
    #[arg(long)]
    out: Option<PathBuf>,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options { url, timeout, out } = args;
    let hits = cdp_sniff_page_media(&url, timeout)?;
    println!(
        "CdpSniff captured {} clean media hits from {}",
        hits.len(),
        url
    );
    for (i, h) in hits.iter().take(20).enumerate() {
        println!(
            "  [{}] ({}) len={} ephem={} | {}",
            i + 1,
            h.kind,
            h.content_length,
            h.ephemeral,
            h.media_url
        );
    }
    if let Some(out_path) = out {
        if let Some(p) = out_path.parent() {
            if !p.as_os_str().is_empty() {
                std::fs::create_dir_all(p)?;
            }
        }
        std::fs::write(&out_path, serde_json::to_string_pretty(&hits)?)?;
        println!("Saved CDP hits -> {}", out_path.display());
    }
    Ok(())
}
