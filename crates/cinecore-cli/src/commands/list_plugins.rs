use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long, default_value = "plugins")]
    plugins_dir: PathBuf,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options { plugins_dir } = args;
    let plugins = list_style_plugins(&plugins_dir)?;
    println!("Style Plugins ({}):", plugins.len());
    for p in plugins {
        println!(
            "  - {} ({}) [quote_break={}, story_lock={}] — {}",
            p.name, p.display_name, p.quote_break_enabled, p.default_story_lock, p.description
        );
    }
    Ok(())
}
