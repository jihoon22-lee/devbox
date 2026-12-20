"""Synthetic Windows measurements. No processes, windows or network."""
from pathlib import Path
import json
import tempfile
import unittest
from types import SimpleNamespace
from unittest.mock import Mock, patch

import driver_support
import evidence
import sc10


def result():
    return dict(appPid=71, port=39234, labels=["popout-agent-736331302d61", "popout-agent-736331302d62"],
                cleaned=True, stopPingsFailed=False,
                echo=dict(warmup=10, inputBytes=1, samples=[10] * 189 + [25] * 11),
                flood=dict(bytes=100_000_000, started=100, finished=200, recoveryMs=1000),
                pings=[dict(started=100+i, finished=101+i, ms=1) for i in range(19)]
                      + [dict(started=200, finished=300, ms=100)])


class TerminalAcceptance(unittest.TestCase):
    def test_installed_view_matches_the_same_native_process_after_measurement(self):
        trace = {"firstDataPainted": [{"run": "71", "elapsed_ms": 2100, "visible": "true"}],
                 "startPhases": [{"run": "71", "phase": "bridge", "elapsed_ms": 1800}]}
        sample = dict(cpuPercent=12.5, rssMiB=38.0, p50Ms=1.6, p95Ms=2.7,
                      active=7, firstMs=2100, bridgeMs=1800)
        self.assertEqual(sc10.performance_reading(sample, 71, trace), {**sample, "status": "PASS"})
        for field, invalid in [("cpuPercent", -1), ("rssMiB", 0), ("active", True),
                               ("p95Ms", 1.5), ("firstMs", 2200), ("bridgeMs", 1802),
                               ("p50Ms", float("nan")), ("extra", "no raw text")]:
            report = sc10.performance_reading({**sample, field: invalid}, 71, trace)
            self.assertEqual(report, {"status": "FAIL"})
        self.assertEqual(sc10.performance_reading(sample, 72, trace), {"status": "FAIL"})
        self.assertEqual(sc10.performance_reading(None, 71, trace), {"status": "NOT_RUN"})
        source = (evidence.BASE / "native-cdp.ps1").read_text()
        self.assertLess(source.index("await q.cleanup()"), source.index("devboxSC10.performanceView()"))
        self.assertIn("if ($cleaned -and -not $failureAt)", source)

    def test_bound_case_is_never_default_or_mixed_with_other_activity(self):
        self.assertNotIn("SC10", driver_support.selected_cases("fresh"))
        self.assertEqual(driver_support.selected_cases("fresh", "A1,A2,SC10,A6,A7,M4"), list(sc10.CASES))
        self.assertIn("SC10", evidence.REQUIRES_NATIVE)
        for cases in ("SC10", "A1,A2,SC10", "A1,A2,SC10,C1,A6,A7,M4"):
            with self.assertRaises(ValueError):
                driver_support.selected_cases("fresh", cases)

    def test_the_generated_probe_cannot_be_replaced_after_approval(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "app/dist/acceptance/terminal-probe.js"
            path.parent.mkdir(parents=True)
            path.write_text("var devboxSC10=" + "x" * 2000)
            digest = sc10.probe_digest(tmp)
            data = sc10.approved_bytes(tmp, digest)
            self.assertEqual(path.read_bytes(), data)
            path.write_bytes(data + b"x")
            with self.assertRaises(ValueError):
                sc10.approved_bytes(tmp, digest)
            path.rename(path.with_suffix(".old"))
            path.symlink_to(path.with_suffix(".old"))
            with self.assertRaises(ValueError):
                sc10.probe_digest(tmp)

    def test_recompute_all_percentiles_and_include_outstanding_ping(self):
        sample = result()
        verdict = sc10.evaluate(sample, 71, 39234)
        self.assertTrue(verdict["pass"])
        self.assertEqual([verdict[k] for k in ("p50", "p95", "pingCount", "pingP95")], [10, 25, 20, 1])
        sample["pings"][-2]["ms"] = 150
        sample["pings"][-1]["ms"] = 150
        self.assertFalse(sc10.evaluate(sample, 71, 39234)["pass"])
        sample = result()
        sample["echo"]["samples"] = [26] * 200
        self.assertFalse(sc10.evaluate(sample, 71, 39234)["pass"])
        sample = result()
        sample["flood"]["recoveryMs"] = 1001
        self.assertFalse(sc10.evaluate(sample, 71, 39234)["pass"])

    def test_missing_or_unowned_evidence_cannot_pass(self):
        for mutate in (lambda r: r.update(appPid=72), lambda r: r.update(port=39235),
                       lambda r: r.update(labels=["main"] * 2), lambda r: r.update(cleaned=False),
                       lambda r: r["pings"].pop(), lambda r: r["echo"]["samples"].pop(),
                       lambda r: r["echo"].update(warmup=0), lambda r: r["flood"].update(bytes=100),
                       lambda r: r["pings"][0].update(ms=float("nan")),
                       lambda r: r["pings"][-1].update(started=190, finished=199),
                       lambda r: r["pings"][0].update(started=101),
                       lambda r: r["pings"][-1].update(started=201)):
            sample = result()
            mutate(sample)
            with self.assertRaises(ValueError):
                sc10.evaluate(sample, 71, 39234)

    def test_echo_failure_never_counts_as_success_even_with_complete_samples(self):
        for failure in (None, {}, dict(phase="warmup", ordinal=1, reason="timer",
                                       elapsedMs=1000, otherData=False, closeFailed=False)):
            with self.assertRaises(ValueError):
                sc10.evaluate(dict(result(), echoFailure=failure), 71, 39234)

    def test_stop_pings_requires_a_verified_boolean_even_with_complete_measurements(self):
        self.assertTrue(sc10.evaluate(result(), 71, 39234)["pass"])
        for invalid in (True, None, 0, 1, "false", [], {}):
            with self.subTest(invalid=invalid), self.assertRaises(ValueError):
                sc10.evaluate(dict(result(), stopPingsFailed=invalid), 71, 39234)
        missing = result()
        del missing["stopPingsFailed"]
        with self.assertRaises(ValueError):
            sc10.evaluate(missing, 71, 39234)

    def test_final_ping_stop_records_a_separate_result_even_after_an_earlier_failure(self):
        source = (evidence.BASE / "native-cdp.ps1").read_text(encoding="ascii")
        final = source.split("$failureAt=$phase", 1)[1].split("# Separate UI evidence", 1)[0]
        self.assertEqual(final.count("q.stopPings();return true"), 1)
        self.assertIn("$stopPingsFailed=$true", final)
        self.assertIn("$stopped -isnot [bool] -or !$stopped", final)
        self.assertLess(final.index("$stopPingsFailed=$true"), final.index("q.stopPings()"))
        self.assertLess(final.index("$stopped -isnot [bool]"), final.index("$stopPingsFailed=$false"))
        self.assertLess(final.index("$stopPingsFailed=$false"), final.index("if (!$failureAt)"))
        self.assertIn("stopPingsFailed=$stopPingsFailed", source.split("$report+=@{appPid=", 1)[1])

    def test_echo_failure_schema_does_not_allow_arbitrary_text_or_impossible_waits(self):
        sample = dict(phase="sample", ordinal=200, reason="timer",
                      elapsedMs=1342, otherData=True, closeFailed=False)
        for fields in ({}, dict(reason="ended", ordinal=1, elapsedMs=0, otherData=False),
                       dict(reason="writeRejected", phase="warmup", ordinal=10, closeFailed=True),
                       dict(reason="endedBeforeWrite", elapsedMs=None, otherData=False),
                       dict(elapsedMs=60000)):
            self.assertTrue(sc10.valid_echo_failure({**sample, **fields}))
        for fields in (dict(phase="WARMUP"), dict(phase="warmup", ordinal=11), dict(ordinal=201),
                       dict(ordinal=0), dict(ordinal=True), dict(reason="timer\n"), dict(elapsedMs=True),
                       dict(elapsedMs=-1), dict(elapsedMs=60001), dict(elapsedMs=None), dict(elapsedMs=1.5),
                       dict(reason="endedBeforeWrite", elapsedMs=None), dict(reason="endedBeforeWrite", otherData=False),
                       dict(otherData=1), dict(closeFailed=0), dict(extra="discard")):
            self.assertFalse(sc10.valid_echo_failure({**sample, **fields}))
        for value in (None, {}, "discard", [], [sample]):
            self.assertFalse(sc10.valid_echo_failure(value))

    def test_run_pins_owner_and_discards_only_the_owned_probe_on_failure(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            p = root / "app/dist/acceptance/terminal-probe.js"
            p.parent.mkdir(parents=True)
            p.write_text("var devboxSC10=1")
            evidence_dir = root / "run"
            (evidence_dir / "cases").mkdir(parents=True)
            launch = evidence_dir / "native-launch-candidate.json"
            launch.write_text('{"pid":71,"cdpPort":39234,"updateFixture":""}')
            stage = evidence_dir / "terminal-probe.js"
            runner = SimpleNamespace(args=SimpleNamespace(worktree=tmp), token="token", evidence=evidence_dir,
                                     ownership=evidence_dir / "ownership.json", windows=str, case_result=Mock(),
                                     native=Mock(side_effect=RuntimeError("transport")))
            with patch.object(sc10, "debug_port", return_value=39234), patch.object(sc10, "PROBE_SHA256", sc10.probe_digest(tmp)):
                with self.assertRaisesRegex(RuntimeError, "transport"):
                    sc10.run(runner)
                self.assertFalse(stage.exists())
                runner.native = Mock(return_value=result())
                sc10.run(runner)
                self.assertEqual(runner.case_result.call_args.args[:2], ("SC10", "PASS"))
                self.assertFalse(stage.exists())
                failed = result()
                failed.update(cleaned=False, failureAt="cleanup", cleanupIds=["t" + "a" * 32])
                runner.native = Mock(return_value=failed.copy())
                sc10.run(runner)
                self.assertEqual(runner.case_result.call_args.args[:3], ("SC10", "FAIL", ["cases/SC10.json"]))
                saved = json.loads((evidence_dir / "cases/SC10.json").read_text())
                self.assertEqual(saved["cleanupIds"], failed["cleanupIds"])
                self.assertEqual(saved["echo"]["samples"], failed["echo"]["samples"])
                detail = dict(phase="sample", ordinal=200, reason="timer",
                              elapsedMs=1234, otherData=False, closeFailed=True)
                aborted = dict(failed, echo=None, flood=None, pings=[], failureAt="echo", echoFailure=detail,
                               performanceView=None)
                for payload in (dict(result(), failureAt="stop-pings", stopPingsFailed=True),
                                dict(result(), failureAt="flood", flood=None, pings=[], stopPingsFailed=True),
                                dict(aborted, stopPingsFailed=True), dict(result(), stopPingsFailed=True),
                                dict(result(), stopPingsFailed="discard"), dict(aborted, stopPingsFailed=0)):
                    runner.native = Mock(return_value=payload.copy())
                    sc10.run(runner)
                    self.assertEqual(runner.case_result.call_args.args[:2], ("SC10", "FAIL"))
                    saved = json.loads((evidence_dir / "cases/SC10.json").read_text())
                    if payload.get("failureAt"):
                        self.assertEqual(saved["failureAt"], payload["failureAt"])
                    if payload["stopPingsFailed"] is True:
                        self.assertIs(saved["stopPingsFailed"], True)
                    else:
                        self.assertNotIn("stopPingsFailed", saved)
                    self.assertEqual(saved["cleaned"], payload["cleaned"])
                    self.assertEqual(saved.get("cleanupIds"), payload.get("cleanupIds"))
                    self.assertEqual(saved.get("echoFailure"), payload.get("echoFailure"))
                    self.assertEqual(saved["performanceView"]["status"], "NOT_RUN")
                for payload, retain in [(aborted, True), (dict(aborted, cleaned=True, cleanupIds=[]), True),
                                        (dict(aborted, performanceView={"status": "PASS"}), True),
                                        (dict(aborted, appPid=72), False), (dict(aborted, labels=[]), False),
                                        (dict(aborted, echoFailure=dict(detail, extra="discard")), False),
                                        (dict(result(), echoFailure=detail), False),
                                        (dict(result(), echoFailure="discard"), False)]:
                    runner.native = Mock(return_value=payload.copy())
                    sc10.run(runner)
                    self.assertEqual(runner.case_result.call_args.args[:2], ("SC10", "FAIL"))
                    saved = json.loads((evidence_dir / "cases/SC10.json").read_text())
                    self.assertNotIn("discard", json.dumps(saved))
                    expected_view = "NOT_RUN" if payload.get("performanceView") is None else "FAIL"
                    self.assertEqual(saved["performanceView"]["status"], expected_view)
                    if retain:
                        self.assertEqual(saved["failureAt"], "echo")
                        self.assertEqual(saved["echoFailure"], detail)
                        self.assertEqual(saved["cleanupIds"], payload["cleanupIds"])
                    else:
                        self.assertNotIn("echoFailure", saved)
                trace = {"firstDataPainted": [{"run": "71", "elapsed_ms": 2100, "visible": "true"}],
                         "startPhases": [{"run": "71", "phase": "bridge", "elapsed_ms": 1800}]}
                (evidence_dir / "sc2-candidate.json").write_text(json.dumps(trace))
                view = dict(cpuPercent=12.5, rssMiB=38.0, p50Ms=1.6, p95Ms=2.7,
                            active=7, firstMs=2100, bridgeMs=1800)
                for invalid in [dict(appPid=72), dict(port=39235), dict(labels=[]), dict(cleaned=False),
                                dict(failureAt="cleanup"), dict(cleanupIds=["left"]),
                                dict(stopPingsFailed=True), dict(stopPingsFailed="false"), {}]:
                    with self.subTest(invalid=invalid):
                        payload = result()
                        payload.update(invalid, performanceView=view)
                        # A slow terminal alone does not invalidate the independent view reading.
                        payload["flood"]["recoveryMs"] = 1001
                        runner.native = Mock(return_value=payload)
                        sc10.run(runner)
                        self.assertEqual(runner.case_result.call_args.args[:2], ("SC10", "FAIL"))
                        saved = json.loads((evidence_dir / "cases/SC10.json").read_text())
                        self.assertEqual(saved["performanceView"]["status"], "FAIL" if invalid else "PASS")
                stage.write_text("foreign")
                with self.assertRaises(FileExistsError):
                    sc10.run(runner)
                self.assertEqual(stage.read_text(), "foreign")

    def test_fixed_native_sequence_is_bound_to_the_two_popouts(self):
        source = (evidence.BASE / "native-cdp.ps1").read_text(encoding="ascii")
        for marker in ["The debug port listener does not descend", "Probe digest mismatch",
                       "popout_create", "sc10-a", "sc10-b", "echo(200)", "beginFlood()",
                       "pingUntilStopped()", "startFlood()", "finishFlood()", "stopPings()", "cleanup()"]:
            self.assertIn(marker, source)
        self.assertIn(sc10.PROBE_SHA256, source)
        self.assertIn("exceptionDetails.exception.description", source)
        self.assertIn("t[0-9a-f]{32}", source)
        self.assertIn("cleanupIds=", source)
        self.assertEqual(source.count("q.echo(200)"), 1)
        self.assertIn('["sc10-a","sc10-b"]', source)
        self.assertIn("catch(e){return q.echoFailure(e)}", source)
        self.assertLess(source.index("throw 'Incomplete echo'"), source.index("await q.beginFlood()"))
        self.assertIn("if (!$failureAt) {$failureAt='stop-pings'}", source)
        self.assertIn("if (!$failureAt) {$failureAt='cleanup'}", source)
        self.assertNotIn("[string]$Expression,", source)
        self.assertNotIn("Browser.close", source)
