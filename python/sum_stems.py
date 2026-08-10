#!/usr/bin/env python3
"""
Stem-summing bridge script for stem-based mastering.

Sums multiple stem WAV files into one mix at unity gain — no gain,
normalization, or dynamics processing happens here. Preserving each
stem's exact level relative to the others (the mix balance set in the
user's DAW) is the entire point; all loudness/dynamics work happens
afterward, once, on the summed result via the normal mastering pipeline.

Receives a single JSON argument: {"stems": [...paths], "output": "...", "bit_depth": 24}
"""

import json
import sys
import os
import numpy as np
import soundfile as sf


def main():
    if len(sys.argv) < 2:
        print(json.dumps({"error": "No arguments provided"}))
        sys.exit(1)

    try:
        request = json.loads(sys.argv[1])
    except json.JSONDecodeError as e:
        print(json.dumps({"error": f"Invalid JSON: {e}"}))
        sys.exit(1)

    stem_paths = request.get("stems", [])
    output_path = request.get("output")
    bit_depth = request.get("bit_depth", 24)

    if not stem_paths or not output_path:
        print(json.dumps({"error": "Missing required fields: stems, output"}))
        sys.exit(1)

    for path in stem_paths:
        if not os.path.exists(path):
            print(json.dumps({"error": f"Stem file not found: {path}"}))
            sys.exit(1)

    try:
        sum_stems(stem_paths, output_path, bit_depth)
        print(json.dumps({
            "output": output_path,
            "message": f"Summed {len(stem_paths)} stems",
        }))
    except Exception as e:
        print(json.dumps({"error": str(e)}))
        sys.exit(1)


def sum_stems(stem_paths, output_path, bit_depth):
    loaded = []
    sample_rate = None

    for path in stem_paths:
        audio, sr = sf.read(path, always_2d=True)  # frames x channels
        if sample_rate is None:
            sample_rate = sr
        elif sr != sample_rate:
            raise ValueError(
                f"Sample rate mismatch: '{path}' is {sr} Hz, expected {sample_rate} Hz"
            )
        loaded.append(audio)

    target_frames = max(a.shape[0] for a in loaded)
    target_channels = 2 if any(a.shape[1] >= 2 for a in loaded) else 1

    summed = np.zeros((target_frames, target_channels), dtype=np.float64)

    for audio in loaded:
        frames, channels = audio.shape

        # Upmix mono to stereo (duplicate to both channels) if the target is
        # stereo — this does not change perceived level, just channel count.
        if target_channels == 2 and channels == 1:
            audio = np.repeat(audio, 2, axis=1)
        elif target_channels == 1 and channels >= 2:
            # Shouldn't normally happen (target is stereo whenever any stem
            # is), but guard anyway: downmix by averaging.
            audio = audio.mean(axis=1, keepdims=True)

        # Pad shorter stems with silence rather than trimming longer ones —
        # a stem ending early (e.g. no vocal in the intro) is normal.
        if frames < target_frames:
            pad = np.zeros((target_frames - frames, target_channels), dtype=audio.dtype)
            audio = np.concatenate([audio, pad], axis=0)

        summed += audio.astype(np.float64)

    # Insurance only, not gain-staging: guard against corrupt/NaN input and
    # truly pathological overflow. The real gain-staging and limiting for
    # the combined mix happens in the mastering pass that runs after this.
    summed = np.nan_to_num(summed, nan=0.0, posinf=16.0, neginf=-16.0)
    summed = np.clip(summed, -16.0, 16.0)

    subtype_map = {16: "PCM_16", 24: "PCM_24", 32: "FLOAT"}
    subtype = subtype_map.get(bit_depth, "PCM_24")
    sf.write(output_path, summed, sample_rate, subtype=subtype)


if __name__ == "__main__":
    main()
