# Subtitle synchronization

From the runtime root, run `cargo test --locked -p subtitle-sync` or
`cargo build --locked --release -p subtitle-sync`. The crate uses only the
Rust standard library. Link **one** of the standalone static library or the
runtime archive built with `cloudstream-runtime/subtitles`, not both.
Apple builds can request the archives with `RUNTIME_SUBTITLES=1` and export
the Swift binding with `prepare-ios-host.py --subtitles`.

1. Parse SRT, WebVTT or ASS/SSA dialogue with `parse`, or supply ordered
   `Cue` values directly. Input uses UTF-8 or BOM-marked UTF-16, with a
   Windows-1252 fallback for non-Unicode sidecars. Use seconds for timestamps
   and video duration.
2. Call `estimate` with the subtitles to correct first and the video-clock
   reference second. Choose Text, Timing, Speech, Pauses or Automatic.
   For multiple references, call `evaluate` per reference and pass the
   evidence to `consensus`. Repeated tracks are not independent votes.
3. Keep the original track when there is no reliable fit. Otherwise use
   `Alignment::correct` per interval. It applies rate, delay and edits;
   discard intervals returning None. Apply manual player offsets separately.

## Automatic alignment

Use `Request::start(explicit_file)` to start an independent operation. For each
requested batch, call `Request::analyze` per input (concurrently if available).
Keep successful evidence, including zero fits. Retain the original track only
when `Request::retain` says so. Submit the batch to `Request::complete`:
`ControlFlow::Continue(request)` asks for more input; `Break(fit)` is final.
Submit an empty batch if a source is unavailable. Stop on cancellation.

| Request   | Host input                                              |
| --------- | ------------------------------------------------------- |
| File      | One user-selected file. Success or failure is final.    |
| Embedded  | Available embedded references.                          |
| Providers | External tracks other than the selected track.          |
| Speech    | One timestamped transcript, obtained lazily.            |
| Bridges   | Each distinct retained track plus that same transcript. |
| Pauses    | The transcript again; no second transcription.          |

Rust selects the next request, assesses consensus, and maps each translated
reference to the speech clock before evaluating the selected subtitles.
Do not combine evidence from different requests. The host owns network
concurrency, file permissions, transcript capture and cancellation.

The C equivalents are `ss_start`, `ss_process` (including a retention flag),
and `ss_next`. The latter returns a request, `SS_DONE`, or a negative error.
The optional Apple host drives this protocol with `MediaAlignment.synchronize`.

## Native calls

[SubtitleSync.h](include/SubtitleSync.h) defines the ABI. Calls are synchronous;
run analysis on a worker. Buffers must be valid, aligned and borrowed for the
call, with exclusive access to mutable outputs. No pointers are retained.
Copy emitted UTF-8 before the parser callback returns. Track offsets and lengths
are bytes in the supplied UTF-8 buffer. The optional cancellation callback runs
on the calling thread. Discard output on false; a successful analysis with
zero fit rate has no confirmed correction. Use automatic analysis for consensus.

Limits: 4 MiB ASS/SSA parser input (2 MiB for SRT/WebVTT), 100,000 cues and 8 MiB text per native track,
250,000 words per phrase index, 512 evidence records and 15 edits per fit.

## Offline diversity benchmark

Run from the runtime root with a local corpus (no subtitles are bundled):

```sh
cargo run --locked --release -p subtitle-sync --example diversity -- "$CORPUS" > results.csv
```

Use a whitespace-separated `index.txt` with one title per line:
`numeric_id primary.ass [alternate.srt]`. Put those filenames under
`data/`. Include at least two readable titles; the next readable title
in index order is the unrelated control, wrapping around at the end.

The harness uses the last cue end plus three seconds as a duration proxy.
It tests unchanged tracks, +5.35 s, 25/24 scaling, a 9 s midpoint step,
and masked text with every seventh cue omitted and up to 120 ms jitter.
Mixed adds the unrelated reference; corroborated also adds a synthetic
supporting track with omissions and up to 80 ms jitter. A pass requires
95% of expected starts within 250 ms, counting dropped cues as misses.

For alternate editions, unique common lines at least 30 s apart are masked
in the shifted source. At least ten spanning over half the duration are
needed to score inter-edition agreement. Baseline is before correction;
release and release500 use 250 and 500 ms thresholds respectively. This
does not measure audio sync: neither video nor speech analysis is involved.

A single provider clock among unrelated tracks can establish a constant shift
when the complete ordered text matches, at least 12 distinct lines span 60%
of playback, and all corrected starts and ends agree within 100 ms. Empty or
provisional evidence cannot supply that confirmation. For identically segmented
editions, the edit matcher also tries ordered short lines and checks every
corrected interval before accepting that candidate.

When a verified paired track contains overlapping layers at a clock change,
the edit preserves their ends and rejects a fit that would clip a matched
cue. For noisy tracks the timing fallback votes on independent cue starts
instead of relying on the previous line's end. It requires a unique offset
and broad coverage. For differing editions the text fallback takes one
median vote per ten-second group of shared cue-start phrases and checks
support across all four quarters. It does not infer a changing speed or
override sustained evidence of a conflicting cut.
