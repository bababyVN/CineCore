use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    vault: PathBuf,
    #[arg(long)]
    out_bible: PathBuf,
    #[arg(long, default_value = "scene_sheets")]
    sheets_dir: PathBuf,
    #[arg(long)]
    srt: Option<PathBuf>,
    #[arg(long, default_value = "")]
    film_title: String,
    #[arg(long, default_value = "story_cache")]
    whisper_cache_dir: PathBuf,
    #[arg(long, default_value_t = 48)]
    max_scenes: usize,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        vault,
        out_bible,
        sheets_dir,
        srt,
        film_title,
        whisper_cache_dir,
        max_scenes,
    } = args;
    let bible = index_film_to_story_bible(
        &vault,
        &out_bible,
        &sheets_dir,
        srt.as_deref(),
        &film_title,
        &whisper_cache_dir,
        max_scenes,
    )?;
    println!(
        "Story Bible Indexed [{}]: {} scenes | {} character clusters -> {} (sheets: {})",
        bible.film_title,
        bible.scenes.len(),
        bible.character_map.len(),
        out_bible.display(),
        sheets_dir.display()
    );
    Ok(())
}
