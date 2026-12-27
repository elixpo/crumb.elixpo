---
name: benchmark-regression-guard
description: Measure before-and-after performance for a sensitive code change or answer whether it slowed down. Skip when there is no performance question or when diagnosis alone is requested.
license: MIT
---

# Benchmark regression guard

## Record a baseline before changing code

1. Pick a representative workload, the metric and unit, and an acceptable
   regression margin. For latency, a 5% margin means the candidate can take up
   to 1.05 times the baseline duration. Agree on a threshold when the result
   will gate a release.
2. Reuse an existing benchmark or add a focused one that runs on both versions.
   Keep setup outside the measured loop unless it is part of the workload.
   Check that the versions produce equivalent output for the same inputs.
3. Record the baseline commit, toolchain, build flags, hardware, inputs, and
   benchmark command. Build and run it before editing the implementation. If
   the change already exists, recover the original revision in an isolated
   worktree and run the same benchmark there before measuring the candidate.
   Mark the comparison inconclusive if the baseline cannot be reproduced.

## Measure both revisions under the same conditions

Use the project's existing local runner. Keep the same optimization level,
input distribution, warmup, concurrency and measurement settings. Warm up each
process. Alternate version order across paired runs to reduce drift, and collect
multiple independent process runs per version. Keep the raw samples and record
any interruptions rather than discarding slow runs without explanation.

- **Rust / Criterion.** Run `cargo bench --bench <target>` in both revisions.
  Use a fixed input, keep setup outside `b.iter`, and consume the result with
  `std::hint::black_box` if the optimizer could eliminate the work.
- **Python / pytest-benchmark.** Run
  `python -m pytest <file> --benchmark-only --benchmark-json=<output>` with the
  existing plugin installed. Put fixture construction outside `benchmark(...)`
  when measuring only the operation. Save each run to a different output file.
- **Go.** Run `go test -run '^$' -bench '^BenchmarkName$' -benchmem -count=10`
  in the benchmark package for each revision. Save both outputs and compare
  them with `benchstat` if it is already available. Repeat across independent
  processes when estimating process-level variability.

Check for CPU scaling, thermal throttling, competing work and shared CI runners.
Warn when these make results unstable. Rerun on an idle, comparable machine if
possible. Use local tools and request approval before any network access for
dependencies. Paid benchmarking services are unnecessary.

## Report the change with uncertainty

Report both estimates, the relative change and its 95% confidence interval.
State what was sampled and which method produced the interval. For paired
latency runs, compute the candidate-to-baseline ratio for each pair, bootstrap
the median ratio by resampling whole pairs, and convert the result to a percent
change with `(ratio - 1) * 100`. Treat each process run as a sample. Inner timing
iterations from the same process do not provide independent observations.
Make the metric's direction explicit, since a higher duration is worse while
higher throughput is better.

For a latency regression margin of 5%, an interval of `[+6%, +10%]` supports a
regression beyond the margin. An interval of `[-1%, +8%]` leaves that decision
inconclusive. An upper bound below `+5%` supports a slowdown smaller than the
margin under the measured conditions. Disclose small samples and unstable
timings. Include the command, revisions, environment and sample count so the
comparison can be repeated.

Use [performance-profile](../../core/performance-profile/SKILL.md) to investigate
a measured regression or locate a bottleneck before choosing a benchmark.
