use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    check: bool,
    /// Explicitly install the non-commercial F5TTS_v1_Base evaluation pack.
    #[arg(long)]
    research: bool,
    #[arg(long)]
    ref_audio: Option<PathBuf>,
    #[arg(long)]
    ref_text: Option<String>,
    #[arg(long, conflicts_with = "script")]
    text: Option<String>,
    /// UTF-8 paragraphs or SRT. SRT cues retain their original timings.
    #[arg(long)]
    script: Option<PathBuf>,
    #[arg(long)]
    out: Option<PathBuf>,
    #[arg(long)]
    out_srt: Option<PathBuf>,
    #[arg(long,default_value="F5TTS_v1_Base",value_parser=["F5TTS_v1_Base","F5TTS_Base"])]
    model: String,
    #[arg(long)]
    ckpt_file: Option<PathBuf>,
    #[arg(long)]
    vocab_file: Option<PathBuf>,
    #[arg(long)]
    vocoder_dir: Option<PathBuf>,
    #[arg(long)]
    home: Option<PathBuf>,
    #[arg(long, default_value_t = 1.0)]
    speed: f64,
    #[arg(long, default_value_t = 24)]
    steps: u32,
    #[arg(long, default_value_t = 42)]
    seed: u32,
    #[arg(long,default_value="auto",value_parser=["auto","cpu","cuda","mps"])]
    device: String,
    /// Optional JSON bank mapping {curious, story, tense, calm} -> {audio, text}
    #[arg(long)]
    ref_bank: Option<PathBuf>,
    /// Enable asymmetric breathing pauses + Broadcast EQ/De-ess -16 LUFS chain
    #[arg(long)]
    humanize: bool,
    /// Best-of-N Whisper QC takes for first 60s Hook cues (WER=0% target)
    #[arg(long, default_value_t = 1)]
    hook_qc_n: u32,
}

pub(super) fn run(a: Options) -> Result<()> {
    let mut cmd =
        if let Some(path) = std::env::var_os("CINECORE_F5_PYTHON").filter(|v| !v.is_empty()) {
            Command::new(path)
        } else {
            Command::new(python_gpu_exe())
        };
    cmd.env("PYTHONUTF8", "1")
        .arg(worker_script_path().with_file_name("voice_f5.py"));
    if a.check {
        cmd.arg("--check");
    }
    if a.research {
        cmd.arg("--research");
    }
    for (flag, value) in [
        ("--ref-audio", a.ref_audio),
        ("--script", a.script),
        ("--out", a.out),
        ("--out-srt", a.out_srt),
        ("--ckpt-file", a.ckpt_file),
        ("--vocab-file", a.vocab_file),
        ("--vocoder-dir", a.vocoder_dir),
        ("--home", a.home),
    ] {
        if let Some(path) = value {
            cmd.arg(flag).arg(path);
        }
    }
    if let Some(s) = a.ref_text {
        cmd.arg("--ref-text").arg(s);
    }
    if let Some(s) = a.text {
        cmd.arg("--text").arg(s);
    }
    cmd.arg("--speed")
        .arg(a.speed.to_string())
        .arg("--steps")
        .arg(a.steps.to_string())
        .arg("--model")
        .arg(a.model)
        .arg("--seed")
        .arg(a.seed.to_string())
        .arg("--device")
        .arg(a.device)
        .arg("--hook-qc-n")
        .arg(a.hook_qc_n.to_string());
    if let Some(bank) = a.ref_bank {
        cmd.arg("--ref-bank").arg(bank);
    }
    if a.humanize {
        cmd.arg("--humanize");
    }
    if !cmd.status()?.success() {
        bail!("Local F5-TTS failed. Run cinecore voice-f5 --check to inspect the local setup.");
    }
    Ok(())
}
