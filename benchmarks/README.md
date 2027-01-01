# Benchmark results and reproduction

Run from the repository root with stable Rust, libzstd and Python 3.
The commands below use uv to supply NumPy. Keep Python assertions enabled.
Raw recordings, trained models and compiled binaries stay local.

| Question | Results and methods | Data files |
|---|---|---|
| How much space does standard compression save? | [Collection benchmarks](../README.md#compression-benchmarks) | [Full collection](full.jsonl), [sample](results.jsonl), [bounded loss](lossy.jsonl) |
| How do I choose block size and read batches? | [Training and migration](../docs/training.md) | [Synthetic windows](training.csv), [real recordings](real.jsonl), [derivatives](derivatives.jsonl) |
| How do EEG preprocessing and prediction affect the signal? | [EEG study](../docs/eeg.md) | [Windows](eeg.jsonl), [fidelity](eeg_fidelity.jsonl), [layers](eeg_layers.jsonl), [spatial](eeg_spatial.jsonl) |
| Which lossless profile should I use? | [Spatial results](../docs/eeg.md#rust-encoder-profiles) | [Native](eeg_native.csv), [portable](eeg_portable.csv), [profiles](eeg_profiles.csv), [advanced](eeg_advanced.csv), [adaptive](eeg_adaptive.csv) |
| What work can move off the recorder? | [Recorder results](../docs/eeg.md#device-encoding-and-cloud-archiving) | [Device](eeg_device.csv), [trained](eeg_trained.csv), [Eco](eeg_eco.csv), [Huffman](eeg_tables.csv), [archive](eeg_archive.csv) |

Other CSV files here include individual runs, memory measurements and
decoder comparisons. Compare rows within a given experiment. The corpus,
container, calibration split and inclusion of process startup vary across
experiments. RSS measures process memory. CPU timings do not measure energy.

## Reproduce the archive comparison from a clean checkout

Download the nine files named in [eeg.sha256](eeg.sha256) from
[PhysioNet EEGMMIDB 1.0.0](https://physionet.org/content/eegmmidb/1.0.0/)
into a flat directory named `target/eeg`. Observe the dataset's citation
and licensing terms. The following builds the original BPS1 reader from
the repository history in a temporary directory. A shallow clone needs
the history containing commit 22925b3.

```sh
set -eu
legacy=$(mktemp -d)
git archive 22925b3 | tar -x -C "$legacy"
cargo build --locked --release --manifest-path "$legacy/Cargo.toml" --target-dir "$legacy/target"
cargo build --locked --release
uv run --with numpy python benchmarks/eeg_archive.py target/eeg \
  target/release/biosignal-codec "$legacy/target/release/biosignal-codec" \
  > target/archive-local.csv
cat target/archive-local.csv
```

This runs current Eco against Archive and verifies the lossless BPS1 export
with the original reader. The published run also compared Eco against a
separate development build from before Archive. To repeat that additional
historical check, replace the first executable argument with that saved
build. Using the current binary twice only checks current Eco consistency.
Append `--check-only` before redirection to skip timing.

The runner checks EDF hashes, extracts digital samples, calibrates on R01,
then verifies R03 and R04 for each subject. Compare the output with
[eeg_archive.csv](eeg_archive.csv). Sizes are bytes and timings are
microseconds. Machine load, CPU and libzstd version can affect results.
See [archive methodology](../docs/eeg.md#offline-archive-compression)
for warmup, sample counts, batching and compatibility details.

The [reproduction run](eeg_archive_repeat.csv) used the commands above.
All six compressed byte totals matched the original run. Timings varied
between runs. Use the same run for both sides of any speed comparison.
