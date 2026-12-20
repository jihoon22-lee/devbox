"""Optional installed Windows terminal timings with a separately approved, fixed probe."""
import hashlib
import json
import math
import os
from pathlib import Path

from common import dump
from update_fixture import debug_port

# Reviewed IIFE from the locked Vite build. The approval covers both helpers pinning this digest.
PROBE_SHA256 = "0db863fe839b52e2dbcc261f67cfb014555a152d305f29fedc9b35c07364cf5d"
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


def same_windows(row, pid, port):
    return (type(row.get("appPid")) is int and type(row.get("port")) is int
            and row["appPid"] == pid and row["port"] == port and row.get("labels") == LABELS)


def valid_echo_failure(sample):
    if (type(sample) is not dict
            or set(sample) != {"phase", "ordinal", "reason", "elapsedMs", "otherData", "closeFailed"}
            or sample["phase"] not in ("warmup", "sample")
            or type(sample["ordinal"]) is not int
            or not 1 <= sample["ordinal"] <= (10 if sample["phase"] == "warmup" else 200)
            or type(sample["otherData"]) is not bool or type(sample["closeFailed"]) is not bool):
        return False
    elapsed = sample["elapsedMs"]
    if sample["reason"] == "endedBeforeWrite":
        return elapsed is None and not sample["otherData"]
    return (sample["reason"] in ("timer", "ended", "writeRejected")
            and type(elapsed) is int and 0 <= elapsed <= 60000)


def require_identity(row, pid, port):
    if (not same_windows(row, pid, port) or row["cleaned"] is not True
            or row.get("stopPingsFailed") is not False
            or row.get("failureAt") or row.get("cleanupIds") or "echoFailure" in row):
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
    if type(row.get("stopPingsFailed")) is not bool:
        row.pop("stopPingsFailed", None)  # Discard malformed input. Missing confirmation fails require_identity.
    if "echoFailure" in row:
        failure = row.pop("echoFailure")
        if (same_windows(row, launch["pid"], port) and row.get("failureAt") == "echo"
                and row.get("echo") is None and valid_echo_failure(failure)):
            row["echoFailure"] = failure
        else:
            row["failureAt"] = "invalid-echo-evidence"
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
