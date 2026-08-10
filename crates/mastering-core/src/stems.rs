//! Stem-based mastering: import multiple stems from a DAW, optionally give
//! each one a light AI EQ pass (no gain/dynamics changes, so the mix balance
//! the user set is preserved exactly), sum them at unity gain, then run the
//! existing full mastering pipeline once on the combined result.

use anyhow::{Context, Result};
use std::path::PathBuf;
use tracing::info;

use crate::analysis::decode::decode_audio;
use crate::backends::ai::AiBackend;
use crate::config::Config;
use crate::pipeline::{self, MasteringJob};
use crate::types::{AiProvider, Backend, MasteringResult, Preset};

/// A mastering job built from multiple stems instead of a single file.
#[derive(Debug, Clone)]
pub struct StemJob {
    pub stem_paths: Vec<PathBuf>,
    pub output_path: Option<PathBuf>,
    pub apply_ai_eq: bool,
    pub ai_provider: Option<AiProvider>,
    pub lmstudio_model: Option<String>,
    pub backend: Backend,
    pub target_lufs: Option<f64>,
    pub bit_depth: Option<u16>,
    pub preset: Option<Preset>,
    pub no_limiter: bool,
}

/// Run the full stem-mastering flow: validate -> (optional per-stem AI EQ)
/// -> sum -> full master pass on the summed file.
pub async fn run_stem_master(job: &StemJob, config: &Config) -> Result<MasteringResult> {
    anyhow::ensure!(!job.stem_paths.is_empty(), "No stems provided");

    info!(
        "Stem mastering pipeline started ({} stems, ai_eq={})",
        job.stem_paths.len(),
        job.apply_ai_eq
    );

    // Step 0: validate each stem exists/is readable, and that they all share
    // a sample rate — mixed sample rates would silently detune/mistime the sum.
    let mut sample_rate: Option<u32> = None;
    for path in &job.stem_paths {
        pipeline::validate_input(path)?;

        let decoded = decode_audio(path).with_context(|| format!("Decoding stem: {}", path.display()))?;
        match sample_rate {
            None => sample_rate = Some(decoded.sample_rate),
            Some(sr) => anyhow::ensure!(
                sr == decoded.sample_rate,
                "Stem sample rates don't match: '{}' is {} Hz, expected {} Hz (from an earlier stem). All stems must share the same sample rate.",
                path.display(),
                decoded.sample_rate,
                sr
            ),
        }
    }

    let temp_dir = std::env::temp_dir().join(format!("audiomaster_stems_{}", std::process::id()));
    std::fs::create_dir_all(&temp_dir)
        .with_context(|| format!("Creating temp working directory: {}", temp_dir.display()))?;

    let bit_depth = job.bit_depth.unwrap_or(config.general.default_bit_depth);
    let scripts_dir = Config::python_scripts_dir();

    // lmstudio_model override applies the same way it does inside pipeline::run(),
    // but we need it here too since our per-stem AI calls don't go through that path.
    let mut ai_config = config.clone();
    if let Some(ref model) = job.lmstudio_model {
        ai_config.ai.lmstudio.model = model.clone();
    }

    let result = run_stem_master_inner(job, config, &ai_config, &temp_dir, bit_depth, &scripts_dir).await;

    // Always clean up temp files, whether we succeeded or failed partway.
    let _ = std::fs::remove_dir_all(&temp_dir);

    result
}

async fn run_stem_master_inner(
    job: &StemJob,
    config: &Config,
    ai_config: &Config,
    temp_dir: &std::path::Path,
    bit_depth: u16,
    scripts_dir: &std::path::Path,
) -> Result<MasteringResult> {
    // Step 1: optional per-stem AI EQ pass (EQ only — no gain/dynamics, so the
    // relative balance between stems is never touched).
    let stems_to_sum: Vec<PathBuf> = if job.apply_ai_eq {
        info!("Applying per-stem AI EQ...");

        let mut ai_backend = AiBackend::new(ai_config);
        if let Some(provider) = job.ai_provider {
            ai_backend = ai_backend.with_provider(provider);
        }

        let apply_script = scripts_dir.join("apply_fx.py");
        anyhow::ensure!(
            apply_script.exists(),
            "DSP bridge script not found at: {}",
            apply_script.display()
        );

        let mut processed = Vec::with_capacity(job.stem_paths.len());
        for (i, stem_path) in job.stem_paths.iter().enumerate() {
            let eq = ai_backend
                .suggest_stem_eq(stem_path)
                .await
                .with_context(|| format!("Getting AI EQ suggestion for stem: {}", stem_path.display()))?;

            info!("  Stem {}: {} EQ band(s) suggested", stem_path.display(), eq.len());

            let processed_path = temp_dir.join(format!("stem_{i}_eq.wav"));
            let request = serde_json::json!({
                "input": stem_path.to_string_lossy(),
                "output": processed_path.to_string_lossy(),
                "params": { "mode": "stem", "eq": eq },
                "bit_depth": bit_depth,
            });

            let output = std::process::Command::new(&config.backends.matchering.python_path)
                .arg(&apply_script)
                .arg(request.to_string())
                .output()
                .with_context(|| format!("Running DSP bridge for stem: {}", stem_path.display()))?;

            if !output.status.success() {
                let stderr = String::from_utf8_lossy(&output.stderr);
                anyhow::bail!("Stem EQ processing failed for {}:\n{stderr}", stem_path.display());
            }

            processed.push(processed_path);
        }
        processed
    } else {
        job.stem_paths.clone()
    };

    // Step 2: sum all stems at unity gain into one intermediate file.
    let summed_path = temp_dir.join("summed_mix.wav");
    let sum_script = scripts_dir.join("sum_stems.py");
    anyhow::ensure!(
        sum_script.exists(),
        "Stem summing script not found at: {}",
        sum_script.display()
    );

    info!("Summing {} stems...", stems_to_sum.len());
    let sum_request = serde_json::json!({
        "stems": stems_to_sum.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>(),
        "output": summed_path.to_string_lossy(),
        "bit_depth": bit_depth,
    });

    let output = std::process::Command::new(&config.backends.matchering.python_path)
        .arg(&sum_script)
        .arg(sum_request.to_string())
        .output()
        .context("Running stem summing script")?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        anyhow::bail!("Stem summing failed:\n{stderr}");
    }

    // Step 3: run the existing, already-hardened full mastering pipeline on
    // the summed file — unchanged, so every fix that pipeline already has
    // (loudness targeting, true-peak safety limiter, etc.) applies here too.
    let final_output_path = job.output_path.clone().unwrap_or_else(|| {
        let first_stem_dir = job.stem_paths[0]
            .parent()
            .unwrap_or(std::path::Path::new("."));
        first_stem_dir.join("stem_master.wav")
    });

    let mastering_job = MasteringJob {
        input_path: summed_path,
        output_path: Some(final_output_path),
        reference_path: None,
        backend: job.backend,
        ai_provider: job.ai_provider,
        lmstudio_model: job.lmstudio_model.clone(),
        bit_depth: job.bit_depth,
        format: None,
        target_lufs: job.target_lufs,
        no_limiter: job.no_limiter,
        preset: job.preset,
        dry_run: false,
    };

    pipeline::run(&mastering_job, config).await
}
