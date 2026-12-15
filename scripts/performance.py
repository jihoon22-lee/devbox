"""Fixed synthetic inputs only. Run with pnpm perf under verify-resources.py."""
import argparse
import json
import math
from pathlib import Path
import statistics
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
# (samples per trial, p50 ceiling, p95 ceiling, measured reference p95 on this fixture)
BUDGETS = {
    "indent100k": (100, 0.2, 0.2, 0.0530),
    "log32KiB": (100, 5, 5, 0.2204),
    "fileScore100k": (30, 50, 50, 21.3035),
    "top50of100k": (30, 25, 25, 12.5077),
    "linuxPty": (50, 1, 2, 0.868),
}
COUNTS = {"fileTop5", "fileRecall", "koreanQueries", "koreanHits"}


def read_metrics(output, required):
    data = {}
    for line in output.splitlines():
        _, sep, raw = line.partition("devbox-metric ")
        if not sep:
            continue
        row = json.loads(raw)
        if not isinstance(row, dict) or data.keys() & row.keys():
            raise ValueError("invalid or duplicate measurements")
        data.update(row)
    if data.keys() != required:
        raise ValueError(f"expected {sorted(required)}, received {sorted(data)}")
    return data


def collect(args, required):
    output = subprocess.run(args, cwd=ROOT, text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    if output.returncode:
        print(output.stdout, file=sys.stderr)
        output.check_returncode()
    return read_metrics(output.stdout, required)


def accuracy(counts):
    if (counts.keys() != COUNTS or any(type(value) is not int for value in counts.values())
            or not 190 <= counts["fileTop5"] <= 200 or counts["fileRecall"] != 367927
            or counts["koreanQueries"] != 159 or counts["koreanHits"] != 167):
        raise ValueError(f"search accuracy regression: {counts}")
    return counts


def evaluate(name, samples, *more):
    n, median_limit, limit, reference = BUDGETS[name]
    trials = [samples, *more]
    for trial in trials:
        if (not isinstance(trial, list) or len(trial) != n
                or any(type(t) not in (int, float) or t < 0 or not math.isfinite(t) for t in trial)):
            raise ValueError(f"invalid {name} timing samples")
    values = [sorted(trial) for trial in trials]
    p50 = statistics.median(trial[math.ceil(n * .50) - 1] for trial in values)
    p95 = statistics.median(trial[math.ceil(n * .95) - 1] for trial in values)
    status = "slow" if p50 > median_limit else "slow-tail" if p95 > limit else "pass"
    return dict(name=name, unit="ms", n=n, trials=len(trials), p50=p50, p95=p95, limitP95=limit,
                limitP50=median_limit, referenceP95=reference, ratioP95=p95 / reference, status=status)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--suite", choices=["ui", "search", "terminal", "all"], default="all")
    parser.add_argument("--ci", action="store_true", help="report tail-only outliers as CI warnings")
    parser.add_argument("--output", type=Path, help="write raw samples to a new JSON file")
    args = parser.parse_args()
    trials = {}
    counts = {}
    if args.suite in ("ui", "all"):
        ui = collect(["node", "app/acceptance/performance.mjs"], {"indent100k", "log32KiB"})
        trials.update({key: [samples] for key, samples in ui.items()})
    if args.suite in ("search", "all"):
        # Optimize the measured crate, leaving the rest of the test profile cache reusable.
        data = collect(["cargo", "test", "--locked", "--config", "profile.test.package.devbox-search.opt-level=3",
                        "-p", "devbox-search", "--lib", "--", "--include-ignored", "--test-threads=1",
                        "--nocapture", "file_quality_tests::", "fts_tests::korean_corpus"],
                       COUNTS | {"fileScore100k", "top50of100k"})
        counts = accuracy({key: data.pop(key) for key in COUNTS})
        trials.update({key: [samples] for key, samples in data.items()})
    if args.suite in ("terminal", "all"):
        # Diagnostic only. Excludes the renderer and Windows bridge, so cannot establish SC10.
        trials["linuxPty"] = [collect(["cargo", "test", "--locked", "-p", "devbox-cli", "--test",
                                       "terminal_latency", "--", "--nocapture"], {"linuxPty"})["linuxPty"]
                              for _ in range(3)]
    results = [evaluate(name, *samples) for name, samples in trials.items()]
    print(json.dumps(dict(counts=counts, results=results), sort_keys=True))
    if args.output:
        with args.output.open("x") as file:
            json.dump(dict(counts=counts, results=results, samples=trials), file, sort_keys=True)
    failed = False
    for row in results:
        slow = row["status"] != "pass"
        if slow or row["p95"] > 2 * row["referenceP95"]:
            print(("::warning::" if args.ci else "") + f"{row['name']} p95 {row['p95']:.4f}ms "
                  f"({row['ratioP95']:.5g}x reference), {row['status']}", file=sys.stderr)
        failed |= slow and (not args.ci or row["status"] == "slow")
    return int(failed)


if __name__ == "__main__":
    sys.exit(main())
