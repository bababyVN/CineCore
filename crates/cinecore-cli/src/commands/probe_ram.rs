use super::*;

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    urls: String,
    #[arg(long)]
    topic: String,
    #[arg(long, default_value = "")]
    cue: String,
    #[arg(long, default_value_t = 240)]
    min_short_side: u32,
}

pub(super) fn run(args: Options) -> Result<()> {
    let Options {
        urls,
        topic,
        cue,
        min_short_side,
    } = args;
    let cfg = RamProbeConfig {
        min_short_side,
        ..RamProbeConfig::default()
    };
    let url_list: Vec<String> = urls
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    let mut probed = Vec::with_capacity(url_list.len());
    for u in &url_list {
        match probe_url_in_ram(u, &cfg) {
            Ok(r) => probed.push(r),
            Err(e) => println!("FAIL probe {u}: {e}"),
        }
    }
    let py = python_gpu_exe();
    let script = worker_script_path();
    let verdicts = filter_ram_frames_with_gpu(&probed, &topic, &cue, &py, &script)?;
    for (pr, v) in probed.iter().zip(verdicts.iter()) {
        println!(
            "[{}] {}x{} ({:.1}s) | topic={:.3} cue={:.3} pen={:.2} score={:.2} | {} -> {}",
            if v.pass { "PASS" } else { "DROP" },
            pr.width,
            pr.height,
            pr.duration_s,
            v.topic_sim,
            v.cue_sim,
            v.resolution_penalty,
            v.combined_score,
            if v.reject_reason.is_empty() {
                "ok"
            } else {
                v.reject_reason.as_str()
            },
            v.url
        );
    }
    Ok(())
}
