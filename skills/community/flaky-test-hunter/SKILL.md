---
name: flaky-test-hunter
description: Find and fix flaky tests — tests that pass and fail on the same code — by rerunning them, isolating shared state, time, ordering, and network dependencies, and quarantining only as a last resort with a tracking note. Use when a test "sometimes fails", CI is red intermittently, or a failure disappears on rerun. Do not use for a test that fails every time (that is the core test-repair skill) or for diagnosing a non-test failure from logs (that is failure-autopsy).
license: MIT
---

# Flaky test hunter

A flaky test passes and fails on the same code, with no change in between.
Treat "it passed on rerun" as evidence to collect, never as a fix. The job
is to name the cause, show the evidence for it, and remove the dependency
that makes the result nondeterministic — not to make the red go away.

This skill is for *intermittent* failures. A test that fails every run is
deterministic: use the core `test-repair` skill. A crash or wrong result
outside a test suite is `failure-autopsy`. If the flake turns out to be a
real product bug that only sometimes triggers (a race in the code under
test), say so plainly and fix or report the product bug; do not "fix" the
test to stop noticing it.

## 1. Prove it is flaky before hunting

Record the exact failure first: test name, commit, command, environment
(local or CI, OS, parallelism), and the full assertion output. Redact any
secrets or tokens that appear in logs; never print or paste them.

Then rerun the single test N times on unchanged code and count, do not
eyeball. Start with 20 runs; go to 50–100 for a rare flake (roughly, a
1-in-20 flake needs ~60 runs to show up with 95% confidence). Report the
rate as `failed k/N`, not "sometimes".

```bash
# cargo: no built-in repeat, loop it. --exact pins one test.
fails=0; for i in $(seq 1 20); do
  cargo test <test_name> -- --exact --nocapture || fails=$((fails+1))
done; echo "failed $fails/20"

# pytest: node id pins one test. (--count needs the pytest-repeat plugin;
# do not assume it is installed.)
fails=0; for i in $(seq 1 20); do
  python -m pytest -q 'tests/test_x.py::test_name' || fails=$((fails+1))
done; echo "failed $fails/20"

# jest: -t matches the test name; quote it so the shell does not split it.
fails=0; for i in $(seq 1 20); do
  npx jest path/to/file.test.ts -t 'test name' || fails=$((fails+1))
done; echo "failed $fails/20"

# go: -count reruns in-process and disables the result cache.
go test -run '^TestName$' -count=20 ./pkg/...
```

Use the project's own test command and package manager if it has one
(`make test`, `pnpm jest`, `uv run pytest`); the shapes above are the
fallback, not a replacement. Never rerun against production or a shared
service to reproduce a flake, and do not make network calls the user has
not approved.

If it fails 20/20, stop: it is not flaky, hand it to `test-repair`. If it
passes 20/20 locally but fails in CI, the difference between the two
environments *is* the lead — compare parallelism, CPU count, timezone,
locale, filesystem, available network, and test order before rerunning
more.

## 2. Narrow the trigger: alone, file, suite, shuffled

Run the same test four ways and record each rate. The pattern points at
the cause:

| Result | Likely cause |
| --- | --- |
| Fails alone, intermittently | Time, randomness, network, or a race inside the test/product |
| Passes alone, fails in its file/suite | Shared state or ordering: another test leaves something behind |
| Passes serially, fails in parallel | Shared state under concurrency: same port, file, row, or global |
| Fails only in CI | Environment: timezone, locale, slower CPU, no network, different order |
| Fails only at certain times/dates | Clock, timezone, DST, expiry, or date-boundary logic |

Force the axes one at a time, changing a single variable per experiment:

```bash
# Serial vs parallel
cargo test <test_name> -- --exact --test-threads=1   # then default threads
npx jest path/to/file.test.ts -t 'test name' --runInBand  # then default workers
go test -run '^TestName$' -count=20 -parallel 1 ./pkg/...
python -m pytest -q 'tests/test_x.py::test_name'     # then with -n auto if xdist is used

# Order: shuffle where the runner supports it, and log the seed it prints
go test -shuffle=on -count=5 ./pkg/...
python -m pytest -q --randomly-seed=<seed-from-the-failing-run>  # pytest-randomly, if installed
npx jest --randomize --seed=<seed>                               # if this Jest version supports it
```

For an order-dependent failure, bisect the pair: run the victim test with
half the preceding tests, keep the half that still breaks it, and repeat
until one predecessor remains. That predecessor is the polluter; the victim
is usually innocent. Fix the polluter's cleanup or the shared fixture, not
the victim's assertions.

## 3. Root-cause taxonomy

Name exactly one primary cause (a second contributing cause is allowed).
Each entry lists the usual evidence and the fix that removes the
dependency.

### Shared state

Globals, singletons, module-level caches, a shared database row, a fixed
temp path, a fixed port, environment variables, or files one test writes
and another reads. Evidence: passes alone, fails after a specific
predecessor or under parallelism; failure mentions stale or unexpected
data. Fix: per-test isolation — unique temp directory, ephemeral port
(bind port `0` and read back the assigned port), fresh fixture/database
per test, save-and-restore any global or env var the test mutates, and
cleanup that runs even when the test fails (`defer`, fixture teardown,
`afterEach`). Prefer removing the sharing over adding locks around it.

### Time

Wall-clock reads, `sleep`-then-assert, timeouts tuned to a fast machine,
dates near midnight/month-end/leap day, DST, timezone, token or cache
expiry, and "eventually consistent" reads asserted immediately. Evidence:
fails at certain hours/dates, on slow CI, or with a value off by one unit
(second, day, timezone offset). Fix: inject a fake clock or pass "now" in
as a parameter; set the timezone explicitly in the test; assert on a
condition with a deadline (poll until true or timeout, reporting the last
observed value) instead of sleeping a guessed duration; use durations
relative to a fixed reference time, never to the real clock.

### Ordering

Tests that depend on running before/after another test, on declaration
order, on map/set iteration order, on filesystem listing order, or on
database rows returned without `ORDER BY`. Evidence: fails only shuffled
or only in the full suite; diff shows the same elements in a different
order. Fix: make each test set up its own data; sort before comparing
when order is not the behaviour under test (and assert order explicitly
when it is); add the missing `ORDER BY` in product code if users can see
the nondeterminism too.

### Network and external services

Real HTTP calls, DNS, third-party APIs, rate limits, and services that are
slower or absent in CI. Evidence: timeouts, connection resets, 429/5xx in
the output, passes with network and fails without (or the reverse). Fix:
fake the boundary — a local test server, recorded fixtures, or a stub at
the client interface — so the test asserts on your code's handling, not on
someone else's uptime. Keep at most a small, clearly-labelled integration
test against the real service, and never let it gate every change. Do not
add credentials or call paid APIs to make a test pass.

### Randomness and resources (secondary causes)

Unseeded random data, generated IDs that can collide, hash-seed-dependent
iteration, and resource exhaustion (file descriptors, memory, disk,
connection pools) under parallel load. Evidence: failure output shows a
seed or a generated value; fails only at high parallelism with
"too many open files" or similar. Fix: seed the generator and log the
seed on failure so the case is reproducible; generate unique names from a
counter or UUID rather than a small random space; close what the test
opens; reduce parallelism only as a measured, explained last step, not as
a guess.

## 4. Never mask a flake

These are forbidden as fixes. If one is genuinely unavoidable, it needs a
written explanation in the code and the report — what nondeterminism
remains, why it cannot be removed now, and what bounds it — plus the
user's agreement.

- **No added `sleep`/delay to make a test pass.** Waiting a guessed number
  of milliseconds hides a race and slows every run. Wait on an observable
  condition with a deadline instead.
- **No retries to make a test pass.** Runner-level retry flags, retry
  loops in the test, and "rerun failed jobs" in CI convert a real signal
  into a green check. A bounded retry is defensible only against a known
  external dependency (for example a third-party sandbox that returns
  transient 503s), and then it must log every attempt, cap the count, and
  still fail loudly when exhausted.
- **No weakening the test**: deleting it, loosening an assertion, widening
  a tolerance, catching and ignoring the failure, or `--forceExit`-style
  flags that hide leaked handles. If the assertion is wrong, that is a
  deterministic repair — use `test-repair` and say why the expectation
  changed.
- **No raising timeouts blindly.** A timeout increase needs evidence
  (measured duration on the slowest supported environment) and a margin
  derived from it, not a round number that made CI green once.

## 5. Quarantine is the last resort

Quarantine (skip/xfail/known-flaky list) only when all of these hold: the
flake is proven intermittent with a measured rate, it is blocking other
work, the cause is not yet found or cannot be fixed in this change, and
the user agrees. Never quarantine a deterministic failure or a suspected
product bug — those stay red until fixed.

A quarantine without a tracking note is a deletion in slow motion. Every
quarantined test carries, in code next to the skip marker:

```text
QUARANTINED <date>: fails ~k/N in <environment>, cause unknown/suspected
<taxonomy category>. Tracking: <issue link or ID>. Owner: <name>.
Review by <date, at most a few weeks out>. Remove this skip when
<the condition that proves the fix, e.g. 100 consecutive green runs
in CI with the polluter present>.
```

Keep the test running somewhere non-blocking if the runner allows it (a
separate job or report) so the failure rate stays visible, and state the
quarantine, its rate, and its tracking note in your report. An expired
review date means investigate again or escalate — never silently extend.

## 6. Verify the fix at the rate that used to fail

A fix is verified by rerunning enough times that the old rate would almost
certainly have shown up: if it failed ~1/5, 30 green runs is meaningful;
if it failed ~1/50, 30 green runs proves little — say so and run more, or
reproduce the trigger deterministically (the polluter pair, the seed, the
fake-clock boundary) and show that case now passes. Rerun in the
configuration that failed: same parallelism, same order/seed, same
environment where possible, plus the surrounding file or package suite so
the fix did not break a neighbour. Then run the repository's required
checks.

## Output

Report in this shape, every time:

```text
Test: <name> (<file>)
Verdict: flaky | deterministic (handed to test-repair) | product bug
Cause: <taxonomy category> — <one sentence>
Evidence: failed k/N alone; k/N in suite; serial vs parallel; seed/order
  or time condition that reproduces it; the polluter, if any
Fix: <what dependency was removed>, or Quarantine: <rate, tracking note,
  owner, review date>
Verification: <reruns in the failing configuration, result>, suite result
Not done: <anything left, e.g. CI-only rerun still needed>
```

Name the cause and the evidence even when the fix is a quarantine, and
never report "fixed" from a single green run.
