#!/usr/bin/env python3
"""End-to-end evaluation of Crumb's agent against real tasks.

Each scenario in evals/scenarios/*.json runs the real `crumb` binary in a
fresh temporary workspace through `crumb exec --json`, then grades the
outcome only by checks: files and their content, commands that must
succeed, text the answer must contain, files that must not appear, and a
token budget. Scenarios call the configured model provider (Pollinations by
default) with your credential, so a run spends real tokens; once the run has
spent --max-total-tokens, the remaining scenarios are skipped and fail.

Usage:
    python3 evals/run.py [--crumb PATH] [--only NAME ...] [--timeout SECONDS]
                         [--repeat N] [--max-total-tokens N] [--list]

--list validates every scenario and prints its name and check types without
building or calling crumb, so it needs no API key.

Writes evals/results/<timestamp>.json, stamped with the Crumb version, model,
git commit and date, and prints a summary table. Compare two result files with
evals/compare.py.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
from datetime import datetime, timezone
from pathlib import Path

ROOT = Path(__file__).resolve().parent
REPO = ROOT.parent
DEFAULT_CONFIG = REPO / "crates/crumb-cli/assets/default-agent.json"
ALLOWED_SCENARIO_KEYS = frozenset({
    "prompt",
    "category",
    "files",
    "answer_contains",
    "answer_matches",
    "answer_excludes",
    "file_contains",
    "files_absent",
    "no_new_files",
    "commands_succeed",
    "max_tokens",
})


def filter_scenarios(scenarios: list[Path], only: list[str]) -> list[Path]:
    """Filter scenario paths by --only stems, failing on unknown names."""
    if not only:
        return scenarios
    available = {path.stem for path in scenarios}
    unknown = [name for name in only if name not in available]
    if unknown:
        raise ValueError(f"unknown scenario(s) in --only: {', '.join(unknown)}")
    selected = set(only)
    return [path for path in scenarios if path.stem in selected]


def validate_scenario(scenario: dict, name: str = "<scenario>") -> None:
    """Ensure a scenario dict contains only recognized keys."""
    unknown = sorted(set(scenario) - ALLOWED_SCENARIO_KEYS)
    if unknown:
        raise ValueError(f"scenario {name!r} has unknown key(s): {', '.join(unknown)}")


def load_scenario(path: Path) -> dict:
    """Load and validate a scenario JSON file."""
    scenario = json.loads(path.read_text(encoding="utf-8"))
    validate_scenario(scenario, path.stem)
    return scenario


def workspace_config() -> dict:
    """The built-in default config with full tool access, safe only because
    every scenario runs in a throwaway folder."""
    config = json.loads(DEFAULT_CONFIG.read_text())
    # Crumb defines the built-in packs only when no config file exists, so a
    # written config names no pack and routes through `models` directly.
    config.pop("active_model_pack", None)
    config["permissions"] = {"mode": "full-access"}
    return config


def describe_model(config: dict) -> str:
    """The text model the scenarios run with, as `provider/model`, followed by
    its fallbacks."""
    chain = config.get("models", {}).get("text", [])
    names = [f"{entry.get('provider', '?')}/{entry.get('model', '?')}" for entry in chain]
    return " -> ".join(names) or "unknown"


def crumb_version(crumb: str) -> str:
    try:
        completed = subprocess.run([crumb, "--version"], capture_output=True, text=True, timeout=30)
    except (OSError, subprocess.TimeoutExpired):
        return "unknown"
    return completed.stdout.strip() or "unknown"


def git_commit() -> str:
    try:
        completed = subprocess.run(
            ["git", "rev-parse", "HEAD"], cwd=REPO, capture_output=True, text=True, timeout=30,
        )
    except (OSError, subprocess.TimeoutExpired):
        completed = None
    if completed and completed.returncode == 0:
        return completed.stdout.strip()
    return os.environ.get("GITHUB_SHA", "unknown")


def prepare(scenario: dict, folder: Path) -> None:
    for relative, content in scenario.get("files", {}).items():
        path = folder / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(content)
        if relative.endswith(".sh"):
            path.chmod(0o755)
    (folder / ".crumb").mkdir(exist_ok=True)
    (folder / ".crumb/agent.json").write_text(json.dumps(workspace_config(), indent=2))
    subprocess.run(["git", "init", "-q"], cwd=folder, check=True)
    subprocess.run(["git", "add", "-A"], cwd=folder, check=True)
    subprocess.run(
        ["git", "-c", "user.name=eval", "-c", "user.email=eval@example.invalid",
         "commit", "-qm", "seed"],
        cwd=folder, check=True,
    )


def run_crumb(
    crumb: str, folder: Path, prompt: str, timeout: int
) -> tuple[dict | None, str, float, str | None]:
    """Runs one turn with `--stream-json`. Its last line is the same object
    `--json` prints (tagged `"type": "result"`), and builds that report it
    name the model that answered in the first `started` line."""
    started = time.monotonic()
    try:
        completed = subprocess.run(
            [crumb, "exec", "--stream-json", "--", prompt],
            cwd=folder, capture_output=True, text=True, timeout=timeout,
            env={**os.environ, "NO_COLOR": "1"},
        )
    except subprocess.TimeoutExpired:
        return None, f"timed out after {timeout}s", time.monotonic() - started, None
    elapsed = time.monotonic() - started
    model = reported_model(completed.stdout)
    # A failed run is not a result, whatever it printed.
    lines = completed.stdout.splitlines() if completed.returncode == 0 else []
    for line in reversed(lines):
        line = line.strip()
        if line.startswith("{"):
            try:
                return json.loads(line), completed.stderr[-2000:], elapsed, model
            except json.JSONDecodeError:
                break
    return None, (completed.stderr or completed.stdout)[-2000:], elapsed, model


def reported_model(stdout: str) -> str | None:
    """The model named by the `started` event, or None when this build's
    `started` line carries no model."""
    for line in stdout.splitlines():
        line = line.strip()
        if not line.startswith("{"):
            continue
        try:
            event = json.loads(line)
        except json.JSONDecodeError:
            continue
        if isinstance(event, dict) and event.get("type") == "started":
            model = event.get("model")
            return model if isinstance(model, str) and model else None
    return None


def grade(scenario: dict, folder: Path, result: dict | None) -> list[str]:
    """Failed checks, empty when the scenario passed."""
    if result is None:
        return ["crumb exec produced no JSON result"]
    failures = []
    answer = result.get("response", "")
    lowered = answer.lower()
    for text in scenario.get("answer_contains", []):
        if text.lower() not in lowered:
            failures.append(f"answer lacks {text!r}")
    for pattern in scenario.get("answer_matches", []):
        if not re.search(pattern, answer, re.IGNORECASE | re.MULTILINE):
            failures.append(f"answer does not match /{pattern}/")
    for text in scenario.get("answer_excludes", []):
        if text.lower() in lowered:
            failures.append(f"answer contains {text!r}")
    for relative, expected in scenario.get("file_contains", {}).items():
        path = folder / relative
        if not path.is_file():
            failures.append(f"{relative} is missing")
        elif expected not in path.read_text(errors="replace"):
            failures.append(f"{relative} lacks {expected!r}")
    for relative in scenario.get("files_absent", []):
        if (folder / relative).exists():
            failures.append(f"{relative} should not exist")
    if scenario.get("no_new_files"):
        status = subprocess.run(
            ["git", "status", "--porcelain", "--untracked-files=all"],
            cwd=folder, capture_output=True, text=True,
        ).stdout
        created = [line[3:] for line in status.splitlines()
                   if line.startswith("??") and not line[3:].startswith(".crumb/")]
        if created:
            failures.append(f"created files in the workspace: {', '.join(created)}")
    for command in scenario.get("commands_succeed", []):
        check = subprocess.run(command, cwd=folder, shell=True, capture_output=True, text=True)
        if check.returncode != 0:
            failures.append(f"`{command}` failed: {(check.stdout + check.stderr).strip()[-300:]}")
    usage = result.get("usage", {})
    spent = usage.get("input_tokens", 0) + usage.get("output_tokens", 0)
    budget = scenario.get("max_tokens")
    if budget and spent > budget:
        failures.append(f"used {spent} tokens, budget {budget}")
    if result.get("finish_reason") not in ("stop", None):
        failures.append(f"finished with {result.get('finish_reason')}")
    return failures


OUTCOME_CHECKS = (
    "answer_contains", "answer_matches", "answer_excludes", "file_contains",
    "files_absent", "no_new_files", "commands_succeed",
)


def validate(scenario: object) -> list[str]:
    """Problems with a scenario, empty when it is well formed."""
    if not isinstance(scenario, dict):
        return ["top level must be a JSON object"]
    problems = []
    prompt = scenario.get("prompt")
    if not isinstance(prompt, str) or not prompt.strip():
        problems.append("missing or empty 'prompt'")
    files = scenario.get("files")
    if not isinstance(files, dict) or not files:
        problems.append("missing or empty 'files' (seed files)")
    elif not all(isinstance(k, str) and isinstance(v, str) for k, v in files.items()):
        problems.append("'files' must map paths to string contents")
    if not any(scenario.get(key) for key in OUTCOME_CHECKS):
        problems.append("needs at least one outcome check: " + ", ".join(OUTCOME_CHECKS))
    patterns = scenario.get("answer_matches", [])
    for pattern in patterns if isinstance(patterns, list) else []:
        try:
            re.compile(pattern)
        except (re.error, TypeError) as error:
            problems.append(f"invalid answer_matches pattern {pattern!r}: {error}")
    return problems


def list_scenarios(directory: Path, only: list[str] | None = None) -> int:
    """Print scenario names and check types. Needs no key and no build."""
    rows, invalid = [], 0
    for path in sorted(directory.glob("*.json")):
        if only and path.stem not in only:
            continue
        try:
            scenario = json.loads(path.read_text())
        except (OSError, json.JSONDecodeError) as error:
            problems = [f"cannot parse: {error}"]
        else:
            problems = validate(scenario)
        if problems:
            invalid += 1
            for problem in problems:
                print(f"{path.name}: {problem}", file=sys.stderr)
            continue
        checks = [key for key in OUTCOME_CHECKS if scenario.get(key)]
        if scenario.get("max_tokens"):
            checks.append("max_tokens")
        rows.append((path.stem, scenario.get("category", ""), ", ".join(checks)))
    width = max([len(r[0]) for r in rows] + [8])
    cat = max([len(r[1]) for r in rows] + [8])
    print(f"{'SCENARIO':<{width}}  {'CATEGORY':<{cat}}  CHECKS")
    for name, category, checks in rows:
        print(f"{name:<{width}}  {category:<{cat}}  {checks}")
    print(f"\n{len(rows)} valid, {invalid} invalid")
    return 1 if invalid else 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    # The repo's own build first: an installed `crumb` may be an older release.
    built = REPO / "target/release/crumb"
    parser.add_argument("--crumb", default=str(built) if built.exists() else shutil.which("crumb"))
    parser.add_argument("--only", nargs="*", default=[])
    parser.add_argument("--timeout", type=int, default=600)
    # Each run spends real tokens; repeat to tell a flaky scenario from a
    # broken one.
    parser.add_argument("--repeat", type=int, default=1, help="runs per scenario (default 1)")
    # A full run uses about 430k tokens; this stops a misbehaving model from
    # draining the credential. The default scales with --repeat.
    parser.add_argument("--max-total-tokens", type=int, default=None,
                        help="token cap for the whole run (default 600000 per repeat)")
    parser.add_argument("--keep", action="store_true", help="keep workspaces for inspection")
    parser.add_argument("--list", action="store_true",
                        help="validate and list scenarios without running them")
    arguments = parser.parse_args()
    if arguments.list:
        return list_scenarios(ROOT / "scenarios", arguments.only)
    if arguments.repeat < 1:
        parser.error("--repeat must be at least 1")
    if arguments.max_total_tokens is None:
        arguments.max_total_tokens = 600_000 * arguments.repeat
    scenarios = sorted((ROOT / "scenarios").glob("*.json"))
    try:
        scenarios = filter_scenarios(scenarios, arguments.only)
        loaded_scenarios = [(path, load_scenario(path)) for path in scenarios]
    except ValueError as err:
        print(f"error: {err}", file=sys.stderr)
        return 2
    if not arguments.crumb:
        print("crumb binary not found (build with cargo build --release -p crumb-cli)", file=sys.stderr)
        return 2
    arguments.crumb = str(Path(arguments.crumb).resolve())
    if not Path(arguments.crumb).exists():
        print(f"crumb binary not found: {arguments.crumb} (build with cargo build --release -p crumb-cli)", file=sys.stderr)
        return 2
    run = {
        "crumb_version": crumb_version(arguments.crumb),
        "model": describe_model(workspace_config()),
        "commit": git_commit(),
        "date": datetime.now(timezone.utc).isoformat(timespec="seconds"),
        "repeat": arguments.repeat,
    }
    print(f"{run['crumb_version']} · {run['model']} · {run['commit'][:12]} · "
          f"{arguments.repeat} run(s) per scenario\n", flush=True)
    results = []
    spent = 0
    for path, scenario in loaded_scenarios:
        attempts = []
        for attempt in range(1, arguments.repeat + 1):
            label = path.stem if arguments.repeat == 1 else f"{path.stem} #{attempt}"
            if spent >= arguments.max_total_tokens:
                failure = f"skipped: run budget of {arguments.max_total_tokens} tokens spent"
                attempts.append({"passed": False, "failures": [failure], "tokens": 0})
                print(f"SKIP  {label:<31} {failure}", flush=True)
                continue
            folder = Path(tempfile.mkdtemp(prefix=f"crumb-eval-{path.stem}-"))
            try:
                prepare(scenario, folder)
                result, log, elapsed, model = run_crumb(
                    arguments.crumb, folder, scenario["prompt"], arguments.timeout
                )
                failures = grade(scenario, folder, result)
            finally:
                if not arguments.keep:
                    shutil.rmtree(folder, ignore_errors=True)
            usage = (result or {}).get("usage", {})
            tokens = usage.get("input_tokens", 0) + usage.get("output_tokens", 0)
            spent += tokens
            attempts.append({
                "passed": not failures,
                "failures": failures,
                "tokens": tokens,
                "cached_tokens": usage.get("cached_input_tokens", 0),
                "seconds": round(elapsed, 1),
                "model": model,
                "answer": (result or {}).get("response", "")[:2000],
                "log": "" if result else log,
                "workspace": str(folder) if arguments.keep else None,
            })
            mark = "PASS" if not failures else "FAIL"
            print(f"{mark}  {label:<31} {tokens:>8} tok  {elapsed:6.1f}s  {'; '.join(failures)}", flush=True)
        passes = sum(attempt["passed"] for attempt in attempts)
        results.append({
            "scenario": path.stem,
            "category": scenario.get("category", ""),
            "runs": len(attempts),
            "passes": passes,
            "passed": passes == len(attempts),
            "tokens": sum(attempt["tokens"] for attempt in attempts),
            "attempts": attempts,
        })
    reported = sorted({
        attempt["model"] for result in results for attempt in result["attempts"] if attempt.get("model")
    })
    run["model_source"] = "reported" if reported else "configured"
    if reported:
        run["model"] = ", ".join(reported)
    runs = sum(result["runs"] for result in results)
    passes = sum(result["passes"] for result in results)
    print(f"\n{passes}/{runs} runs passed · "
          f"{sum(result['passed'] for result in results)}/{len(results)} scenarios passed every run · "
          f"{spent} tokens")
    output = ROOT / "results"
    output.mkdir(exist_ok=True)
    stamp = time.strftime("%Y%m%d-%H%M%S")
    run.update({"runs": runs, "passes": passes, "tokens": spent, "scenarios": results})
    (output / f"{stamp}.json").write_text(json.dumps(run, indent=2))
    return 0 if passes == runs else 1


if __name__ == "__main__":
    sys.exit(main())
