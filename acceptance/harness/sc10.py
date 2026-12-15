"""Optional installed Windows terminal timings with a separately approved, fixed probe."""
import hashlib
import json
import math
import os
from pathlib import Path

from common import dump
from update_fixture import debug_port

# Reviewed IIFE from the locked Vite build. The approval covers both helpers pinning this digest.
PROBE_SHA256 = "a96aa679817ba933e95335b9e1103e933c845babd099456d91c3067e7a2f3442"
CASES = ("A1", "A2", "SC10", "A6", "A7", "M4")
LABELS = ["popout-agent-736331302d61", "popout-agent-736331302d62"]


def probe_bytes(worktree):
    path = Path(worktree).resolve() / "app/dist/acceptance/terminal-probe.js"
    if (path.resolve() != path or not path.is_file() or not 0 < path.stat().st_size <= 131072):
        raise ValueError("Missing or unsafe terminal probe")
    data = path.read_bytes()
    if b"devboxSC10" not in data or len(data) > 131072:
        raise ValueError("Unexpected terminal probe")
    return data


def probe_digest(worktree):
    return hashlib.sha256(probe_bytes(worktree)).hexdigest()


def approved_bytes(worktree, expected):
    data = probe_bytes(worktree)
    if hashlib.sha256(data).hexdigest() != expected:
        raise ValueError("Terminal probe changed after approval")
    return data


def duration(value):
    if type(value) not in (int, float) or not math.isfinite(value) or value < 0:
        raise ValueError("Invalid terminal measurement")
    return value


def require_identity(row, pid, port):
    if (type(row["appPid"]) is not int or type(row["port"]) is not int
            or row["appPid"] != pid or row["port"] != port or row["labels"] != LABELS
            or row["cleaned"] is not True or row.get("failureAt") or row.get("cleanupIds")):
        raise ValueError("Terminal measurement identity or cleanup mismatch")


def evaluate(row, pid, port):
    """Derive the verdict from both windows' measurements, ignoring renderer verdict flags."""
    require_identity(row, pid, port)
    echo, flood = row["echo"], row["flood"]
    values = sorted(duration(t) for t in echo["samples"])
    if len(values) != 200 or echo["warmup"] != 10 or echo["inputBytes"] != 1:
        raise ValueError("Incomplete terminal echo evidence")
    started, finished = duration(flood["started"]), duration(flood["finished"])
    recovery = duration(flood["recoveryMs"])
    if flood["bytes"] != 100_000_000 or not 0 < finished - started <= 60000:
        raise ValueError("Invalid flood evidence")
    if (not row["pings"] or duration(row["pings"][0]["started"]) > started
            or duration(row["pings"][-1]["finished"]) < finished):
        raise ValueError("Ping window did not span the entire flood")
    during = []
    for sample in row["pings"]:
        begin = duration(sample["started"])
        if duration(sample["finished"]) < begin:
            raise ValueError("Inverted ping interval")
        if started <= begin <= finished:
            during.append(duration(sample["ms"]))
    if len(during) < 20:
        raise ValueError("Insufficient concurrent ping samples")
    p50, p95 = values[99], values[189]
    ping = sorted(during)[math.ceil(len(during) * .95) - 1]
    return {"p50": p50, "p95": p95, "pingP95": ping, "pingCount": len(during),
            "recoveryMs": recovery, "floodMs": finished - started,
            "pass": p50 <= 10 and p95 <= 25 and ping <= 100 and recovery <= 1000}


def performance_reading(sample, pid, trace):
    """Cross-check the displayed values against A2. Never preserve free-form page output."""
    if sample is None:
        return {"status": "NOT_RUN"}
    try:
        if set(sample) != {"bridgeMs", "firstMs", "cpuPercent", "rssMiB", "p50Ms", "p95Ms", "active"}:
            raise ValueError("Unexpected fields")
        for value in sample.values():
            duration(value)
        first = trace["firstDataPainted"][0]
        bridge = next(p for p in trace["startPhases"] if p["phase"] == "bridge")
        if (str(pid) != first["run"] or str(pid) != bridge["run"] or first["visible"] != "true"
                or first["elapsed_ms"] != sample["firstMs"] or bridge["elapsed_ms"] != sample["bridgeMs"]
                or sample["p50Ms"] > sample["p95Ms"] or sample["rssMiB"] <= 0
                or type(sample["active"]) is not int or sample["active"] <= 0):
            raise ValueError("Incomplete or mismatched readings")
    except (ValueError, KeyError, IndexError, TypeError, AttributeError, StopIteration, OverflowError):
        return {"status": "FAIL"}
    return {**sample, "status": "PASS"}


def run(session):
    digest = PROBE_SHA256
    port = debug_port(session.token)
    launch = json.loads((session.evidence / "native-launch-candidate.json").read_text())
    if launch["cdpPort"] != port or launch["updateFixture"]:
        raise ValueError("Expected dedicated accept performance launch")
    path = session.evidence / "terminal-probe.js"
    data = approved_bytes(session.args.worktree, digest)
    with path.open("xb") as probe:
        own = os.fstat(probe.fileno())
        probe.write(data)
    try:
        row = session.native("native-cdp.ps1", timeout=210, Action="sc10", Port=port, TimeoutMs=60000,
                             Ownership=session.windows(session.ownership))
    finally:
        if path.is_symlink() or not os.path.samestat(path.stat(), own) or path.read_bytes() != data:
            raise ValueError("Measurement staging changed; retained")
        path.unlink()
    row["probeSha256"] = digest
    view = row.pop("performanceView", None)
    row["performanceView"] = {"status": "NOT_RUN"}
    if view is not None:
        try:
            require_identity(row, launch["pid"], port)
            trace = json.loads((session.evidence / "sc2-candidate.json").read_text())
            row["performanceView"] = performance_reading(view, launch["pid"], trace)
        except (ValueError, KeyError, TypeError, OSError):
            row["performanceView"] = {"status": "FAIL"}
    name = "cases/SC10.json"
    dump(session.evidence / name, row)
    try:
        verdict = evaluate(row, launch["pid"], port)
    except (KeyError, TypeError, ValueError):
        session.case_result("SC10", "FAIL", [name], "Incomplete SC10 measurement or cleanup", surface="installed-native")
        return
    ok = verdict["pass"]
    session.case_result("SC10", "PASS" if ok else "FAIL", [name], None if ok else "SC10 latency budget exceeded",
                        surface="installed-native", measurement=verdict)
