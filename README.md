# AudioMaster (Enhanced)

AI-powered music mastering desktop app built with Rust, Tauri, Vue, and Python — with a stack of real bug fixes and a new stem-based mastering mode added on top of the original project.

## Origin & credit

This project started as a fork of [KEYHAN-A/AudioMaster](https://github.com/KEYHAN-A/AudioMaster). All credit for the original architecture, AI mastering concept, and Tauri/Rust/Python/Vue scaffolding goes to that project. This repository is a from-scratch debugging pass on top of it, plus a genuinely new feature (stem-based mastering, see below). Several of the fixes below have also been proposed back upstream as [pull request #27](https://github.com/KEYHAN-A/AudioMaster/pull/27).

Licensed GPL-3.0-or-later, same as upstream — see [LICENSE](LICENSE).

## Overview

AudioMaster is a music mastering application that combines Rust's performance for audio processing with an LLM-driven mastering-parameter suggestion pipeline, wrapped in a Tauri desktop app. It supports three mastering backends — an AI backend (Ollama, LM Studio, OpenAI, Anthropic, or a custom "KeyhanStudio" endpoint), a reference-based backend (Matchering, spectrally matches your track to a reference), and a local ML backend — plus a CLI tool for scriptable/batch use.

## What's different from upstream

A full debugging session traced why AI mastering was silently failing to produce output, sometimes clipping the result, and occasionally distorting bass — and fixed each root cause:

- **LM Studio / KeyhanStudio provider couldn't be saved as default.** The `AiProvider` enum's serde derive only accepted `lm_studio`/`keyhan_studio` (snake_case), but the frontend sent `lmstudio`/`keyhanstudio`. Saving settings failed with `unknown variant`. Fixed with `#[serde(alias = ...)]`.
- **Ollama produced schema-incompatible JSON and the pipeline died silently.** The Ollama call never sent the system prompt describing the required JSON schema (every other provider did) — the model would return plausible-but-wrong JSON, parsing would fail, and there was no log line explaining why the job just stopped.
- **LM Studio requests were rejected outright with a 400.** `response_format: { "type": "json_object" }` isn't supported by current LM Studio/llama.cpp server builds, which only accept `json_schema` or `text`. Replaced with a full JSON Schema for the mastering-parameters shape, which also constrains the model more reliably than `json_object` ever did.
- **Bit depth was always reported as `null`,** regardless of the actual source file — the analysis code never read it from the decoded audio at all.
- **The Python DSP bridge could clip.** The final loudness-normalization gain stage ran *after* the model's (frequently disabled) limiter with no ceiling check at all — true peak could exceed 0 dBTP even though the source had plenty of headroom. Added an unconditional safety limiter as the actual last stage of the chain, regardless of what the AI decided about its own limiter.
- **Settings silently reset the Python interpreter path on every save.** There was no UI field for `backends.*.python_path`, but the whole config object got rewritten on every Settings save, quietly reverting it to the `python3` default — which resolves to the non-functional Windows Store alias stub on Windows. Added a Python Path field to Settings → Hardware.
- **Backend availability ("Ready"/"N/A" on the AI button) was checked exactly once, at app launch, and never refreshed** — starting LM Studio *after* opening AudioMaster left the AI backend looking permanently unavailable even once it was actually reachable. Now refreshes whenever the Master dialog opens or Settings closes.

## New: Stem Master

A mastering chain built from a single global compressor/limiter/gain setting applied uniformly to a whole track will always overprocess whichever section was already loudest — that's exactly what was happening to bass-heavy drops in testing. Stem Master targets that directly:

1. Import the individual stems you exported from your DAW (bass, vocals, drums, etc. — all as separate WAV files).
2. Optionally, each stem gets a **light, AI-suggested corrective EQ pass** — tonal shaping only, capped at a few dB, with compression/limiting/gain explicitly excluded so the relative level balance between stems is never touched.
3. Stems are **summed at unity gain**, padding shorter stems with silence and upmixing mono to stereo as needed — this step never changes level, only combines.
4. The combined mix runs through the **existing, already-hardened mastering pipeline exactly once** — every fix above applies automatically, with no duplicated logic.

This means the mix balance you set in your DAW is preserved exactly; only the final mastering pass (loudness, dynamics, true-peak safety) ever touches overall level, and it does so once, on the real combined mix, instead of guessing at a single set of numbers for a track whose sections may be wildly different in density.

```bash
# CLI
cargo run -p mastering-cli -- stem-master Bass.wav Vocals.wav Drums.wav \
  --ai-eq --backend ai --ai-provider lmstudio --output FinalMaster.wav
```

Or from the desktop app: click **Stem Master** in the toolbar (or on the empty-state screen), add your stem files, toggle "Apply light AI EQ to each stem" on or off, and click **Master Stems**.

## Tech Stack

| Category | Technology |
|----------|-----------|
| Core (Rust) | Rust 2021, serde, tokio, symphonia, reqwest |
| CLI | clap (derive), tracing, indicatif |
| Desktop App | Tauri 2.x |
| Frontend | Vue 3, Vite |
| DSP bridge | Python 3, pedalboard, matchering, numpy, soundfile |
| AI providers | Ollama, LM Studio, OpenAI, Anthropic, or a custom endpoint |
| Build | Cargo workspace, Vite |
| License | GPL-3.0-or-later |

## Project Structure

```
AudioMaster/
├── Cargo.toml                     # Rust workspace definition
├── package.json                   # Node dependencies (Vite/frontend)
├── LICENSE                        # GPL-3.0 license
├── crates/
│   ├── mastering-core/            # Core audio processing + mastering pipeline library
│   │   └── src/
│   │       ├── analysis/          # Decode + LUFS/peak/frequency analysis
│   │       ├── backends/          # AI / Matchering / LocalMl mastering backends
│   │       ├── pipeline/          # Single-file mastering orchestration
│   │       ├── stems.rs           # Stem Master: per-stem EQ, sum, then pipeline::run()
│   │       ├── config.rs
│   │       └── types.rs
│   └── mastering-cli/             # CLI binary (master, stem-master, analyze, config, backends)
├── src-tauri/                     # Tauri desktop app (Rust side: Tauri commands)
├── src/                           # Vue frontend
│   └── components/                # MasteringDialog, StemMasterDialog, SettingsDialog, ...
├── python/                        # Python DSP bridge
│   ├── requirements.txt
│   ├── apply_fx.py                # EQ/compression/limiting via pedalboard (master + stem modes)
│   ├── sum_stems.py                # Unity-gain stem summing
│   └── matchering_bridge.py
└── docs/ / website/               # Docs and project landing page
```

## Installation

### Prerequisites

- **Rust** — latest stable toolchain (`rustup`)
- **Python 3.10+** — for the DSP bridge (`pip install -r python/requirements.txt`)
- **Node.js 18+** — for the frontend
- An AI provider running locally or an API key: [Ollama](https://ollama.com), [LM Studio](https://lmstudio.ai), OpenAI, or Anthropic — only needed for the "AI" mastering backend.

> **Windows note:** if `python`/`python3` on your PATH resolves to the Microsoft Store stub instead of a real interpreter, set the full path to your interpreter in Settings → Hardware → Python Path, or directly in `~/.config/mastering/config.toml` under `[backends.matchering]` / `[backends.local_ml]`.

### Build & run

```bash
# Python DSP dependencies
pip install -r python/requirements.txt

# Desktop app (dev mode)
npm install
npm run tauri dev

# CLI
cargo build -p mastering-cli --release
cargo run -p mastering-cli -- --help
```

## Usage

### CLI

```bash
# Master a single file
cargo run -p mastering-cli -- master input.wav --output output.wav

# Preview without processing
cargo run -p mastering-cli -- master input.wav --dry-run

# Apply a preset
cargo run -p mastering-cli -- master input.wav --preset streaming

# Choose an AI provider explicitly
cargo run -p mastering-cli -- master input.wav --backend ai --ai-provider lmstudio

# Stem-based mastering
cargo run -p mastering-cli -- stem-master Bass.wav Vocals.wav Drums.wav --ai-eq --output Master.wav

# Check backend availability
cargo run -p mastering-cli -- backends
```

### Desktop App

`npm run tauri dev` launches the GUI. Import files, analyze, then Master All for a single-file master, or use Stem Master for the multi-stem flow described above. Configure AI providers and the DSP Python path in Settings.

## Development

```bash
# Build all workspace crates
cargo build

# Run tests
cargo test -p mastering-core

# Build frontend
npm run build
```

### Known limitations

- The GUI's error dialog component exists but isn't wired up to the mastering flow yet — failures currently only show a bare "ERROR" badge on the track card, with the real error message only visible via the CLI or the app's log file (`%LOCALAPPDATA%/AudioMaster/logs` on Windows). Worth fixing if you're picking this up.
- Small local LLMs are inconsistent about following mastering instructions precisely (e.g. sometimes disabling their own limiter) — the pipeline has an unconditional safety limiter to guard against this, but parameter *quality* still varies by model. Larger/hosted models (OpenAI, Anthropic) tend to be more consistent.
- Stem Master's per-stem EQ pass is deliberately conservative (EQ only, no dynamics) by design — see the "New: Stem Master" section above for why.

## License

GPL-3.0-or-later, inherited from [KEYHAN-A/AudioMaster](https://github.com/KEYHAN-A/AudioMaster).
