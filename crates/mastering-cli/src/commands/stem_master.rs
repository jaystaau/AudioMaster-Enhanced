use anyhow::{Context, Result};
use clap::Args;
use colored::Colorize;
use std::path::PathBuf;

use mastering_core::config::Config;
use mastering_core::stems::{self, StemJob};
use mastering_core::types::{AiProvider, Backend, Preset};

#[derive(Args)]
pub struct StemMasterArgs {
    /// Stem audio files to sum and master (all must share a sample rate)
    #[arg(required = true, num_args = 1..)]
    pub stems: Vec<PathBuf>,

    /// Apply a light AI EQ pass to each stem individually before summing
    /// (no gain/dynamics changes — only tone)
    #[arg(long)]
    pub ai_eq: bool,

    /// Mastering backend for the final pass on the summed mix: auto, matchering, ai, local-ml
    #[arg(short, long, default_value = "auto")]
    pub backend: String,

    /// AI provider: ollama, lmstudio, keyhanstudio, openai, anthropic
    #[arg(long)]
    pub ai_provider: Option<String>,

    /// Output file path for the final master
    #[arg(short, long)]
    pub output: Option<PathBuf>,

    /// Output bit depth: 16, 24, or 32
    #[arg(long)]
    pub bit_depth: Option<u16>,

    /// Target loudness in LUFS for the final master
    #[arg(long)]
    pub target_lufs: Option<f64>,

    /// Mastering preset: streaming, cd, vinyl, loud
    #[arg(short, long)]
    pub preset: Option<String>,

    /// Skip the final limiter
    #[arg(long)]
    pub no_limiter: bool,
}

pub async fn run(args: StemMasterArgs) -> Result<()> {
    let config = Config::load().context("Loading configuration")?;

    for path in &args.stems {
        anyhow::ensure!(path.exists(), "Stem file not found: {}", path.display());
    }

    let backend: Backend = args.backend.parse()?;
    let ai_provider: Option<AiProvider> = args.ai_provider.map(|s| s.parse()).transpose()?;
    let preset: Option<Preset> = args.preset.map(|s| s.parse()).transpose()?;

    if let Some(bd) = args.bit_depth {
        anyhow::ensure!(
            bd == 16 || bd == 24 || bd == 32,
            "Bit depth must be 16, 24, or 32 (got {bd})"
        );
    }

    let job = StemJob {
        stem_paths: args.stems.clone(),
        output_path: args.output,
        apply_ai_eq: args.ai_eq,
        ai_provider,
        lmstudio_model: None,
        backend,
        target_lufs: args.target_lufs,
        bit_depth: args.bit_depth,
        preset,
        no_limiter: args.no_limiter,
    };

    println!(
        "\n{}  {} stem(s)",
        "STEM MASTERING".bold().cyan(),
        args.stems.len()
    );
    for path in &args.stems {
        println!("  - {}", path.display().to_string().white());
    }

    let spinner = indicatif::ProgressBar::new_spinner();
    spinner.set_style(
        indicatif::ProgressStyle::default_spinner()
            .template("{spinner:.cyan} {msg}")
            .unwrap(),
    );
    spinner.set_message(if args.ai_eq {
        "Applying per-stem AI EQ, then summing and mastering..."
    } else {
        "Summing and mastering..."
    });
    spinner.enable_steady_tick(std::time::Duration::from_millis(100));

    let result = stems::run_stem_master(&job, &config).await?;

    spinner.finish_and_clear();

    println!("\n{}", "Results".bold().green());
    println!("  Backend:  {}", result.backend_used.cyan());
    println!("  Output:   {}", result.output_path.display().to_string().white());

    if let Some(ref pre) = result.pre_analysis {
        println!("\n{}", "Summed Mix Analysis (pre-master)".bold().yellow());
        println!("  LUFS:         {:.1}", pre.lufs_integrated);
        println!("  Peak:         {:.1} dB", pre.peak_db);
        println!("  Dynamic Range:{:.1} dB", pre.dynamic_range_db);
    }

    if let Some(ref post) = result.post_analysis {
        println!("\n{}", "Final Master Analysis".bold().green());
        println!("  LUFS:         {:.1}", post.lufs_integrated);
        println!("  Peak:         {:.1} dB", post.peak_db);
        println!("  True Peak:    {:.1} dBTP", post.true_peak_db);
        println!("  Dynamic Range:{:.1} dB", post.dynamic_range_db);
    }

    println!();
    Ok(())
}
