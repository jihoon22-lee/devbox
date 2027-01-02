"""Low-load verification uses the same lock and never records the command."""
import fcntl
import json
import os
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch


RUNNER = Path(__file__).resolve().parents[1] / "verify-resources.py"


class LocalVerification(unittest.TestCase):
    def setUp(self):
        root = tempfile.TemporaryDirectory()
        self.addCleanup(root.cleanup)
        self.root = Path(root.name)
        subprocess.run(["git", "init", "-q", self.root], check=True)
        self.state = self.root / ".git/devbox-verification"
        self.state.mkdir(parents=True)
        self.env = {k: v for k, v in os.environ.items() if not k.startswith("DEVBOX_VERIFY_")}
        self.mem = self.root / "meminfo"
        self.mem.write_text("MemAvailable: 4194304 kB\n")
        self.env.update(DEVBOX_VERIFY_CGROUP="off", DEVBOX_VERIFY_MEMINFO_PATH=str(self.mem))
        self.runner = runpy.run_path(str(RUNNER))

    def invoke(self, *flags, expected, probe="raise AssertionError('unexpected start')"):
        result = subprocess.run(
            [sys.executable, "-B", str(RUNNER), "--local", *flags, "--",
             sys.executable, "-B", "-c", probe, "not-for-report"],
            cwd=self.root, capture_output=True, text=True, env=self.env, timeout=10)
        self.assertEqual(result.returncode, expected, result.stderr)
        self.assertNotIn("not-for-report", result.stdout + result.stderr)
        for path in self.state.glob("*.json"):
            self.assertNotIn("not-for-report", path.read_text())
        return result

    def test_reentered_shared_lock_fails_before_the_long_wait(self):
        for parent in ("lock", "windows-acceptance.lock"):
            self.env.update(DEVBOX_VERIFY_PARENT_LOCK=str(self.state / parent), DEVBOX_VERIFY_WAIT_SECONDS="0.2")
            with self.subTest(parent=parent), (self.state / "lock").open("a+") as lock:
                fcntl.flock(lock, fcntl.LOCK_EX)
                for flags in [(), ("--lock", "windows-acceptance")]:
                    self.assertIn("nested", self.invoke("--wait", *flags, expected=75).stderr)

    def test_local_build_and_windows_acceptance_exclude_each_other(self):
        # Make an accidental launch deterministic even on a busy host. The contender must
        # defer for the lock before taking pressure samples or replacing a peer's report.
        self.mem.write_text("MemAvailable: 3145728 kB\n")
        for key, flags in [("lock", ("--lock", "windows-acceptance")), ("windows-acceptance.lock", ())]:
            with self.subTest(held=key), (self.state / key).open("a+") as lock:
                fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
                original = self.state / "latest.json"
                original.write_text("{}")
                result = self.invoke(*flags, expected=75)
                self.assertIn("deferred: lock", result.stderr)
                self.assertEqual(original.read_text(), "{}")
                with (self.state / ("lock" if flags == () else "windows-acceptance.lock")).open("a+") as other:
                    fcntl.flock(other, fcntl.LOCK_EX | fcntl.LOCK_NB)

    def test_local_wait_drops_partial_locks_then_holds_both_before_pressure_sampling(self):
        supervise = self.runner["supervise"]
        exclusive = fcntl.LOCK_EX | fcntl.LOCK_NB
        names = ("lock", "windows-acceptance.lock")

        def pressure(_budget):
            for name in names:
                with (self.state / name).open("a+") as peer:
                    with self.assertRaises(BlockingIOError):
                        fcntl.flock(peer, exclusive)
            return ["mem_available_mb"]  # Stop before launching a child, independent of host PSI.

        for requested in names:
            with self.subTest(requested=requested), (self.state / names[1]).open("a+") as held:
                fcntl.flock(held, exclusive)

                def release(_delay):
                    with (self.state / names[0]).open("a+") as peer:
                        fcntl.flock(peer, exclusive)
                    fcntl.flock(held, fcntl.LOCK_UN)

                with (patch.dict(os.environ, self.env, clear=True),
                      patch("subprocess.check_output", return_value=str(self.state.parent)),
                      patch("time.sleep", side_effect=release) as sleep,
                      patch.dict(supervise.__globals__, pressure_gate=pressure)):
                    self.assertEqual(supervise([], wait=True, lock_name=requested, local=True), 75)
                sleep.assert_called_once()
                self.assertIn("mem_available_mb", json.loads((self.state / "deferrals.json").read_text()))
                for name in names:
                    with (self.state / name).open("a+") as peer:
                        fcntl.flock(peer, exclusive)

    def test_light_local_limits_override_inherited_ci_budget(self):
        for name in ("BUILD_JOBS", "TEST_THREADS", "WORKERS", "PACKAGES", "CPUS"):
            self.env["DEVBOX_VERIFY_" + name] = "4"
        self.mem.write_text("MemAvailable: 3145728 kB\n")
        self.invoke("--no-lock", expected=0, probe="""
import os
assert len(os.sched_getaffinity(0)) <= 2
assert os.getpriority(os.PRIO_PROCESS, 0) >= 10
for k in ('CARGO_BUILD_JOBS', 'RUST_TEST_THREADS', 'VITEST_MAX_WORKERS',
          'DEVBOX_VERIFY_WORKSPACE_CONCURRENCY', 'DEVBOX_VERIFY_WORKERS', 'DEVBOX_VERIFY_LOCAL'):
    assert os.environ[k] == '1', k
""")
        report, = self.state.glob("run-*.json")
        budget = json.loads(report.read_text())["budget"]
        self.assertTrue(budget["local"])
        self.assertEqual(budget["cpus"], 2)
        self.assertEqual([budget[k] for k in ("memory_high_mb", "memory_max_mb", "swap_max_mb")],
                         [6144, 8192, 1024])
        self.assertFalse((self.state / "deferrals.json").exists())

    def test_lock_then_low_memory_count_separately_without_erasing_a_peer_report(self):
        report = self.state / "latest.json"
        report.write_text("preserve")
        self.mem.write_text("MemAvailable: 4194303 kB\n")
        with (self.state / "lock").open("a+") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            self.invoke(expected=75)
            self.assertEqual(report.read_text(), "preserve")
        self.invoke(expected=75)
        data = json.loads(report.read_text())
        self.assertEqual(data["exit_code"], 75)
        self.assertIn("mem_available_mb", data["deferred"])
        self.assertEqual([s["mem_available_mb"] for s in data["budget"]["pressure"]], [4095, 4095])
        counts = json.loads((self.state / "deferrals.json").read_text())
        self.assertEqual((counts["total"], counts["lock"], counts["mem_available_mb"]), (2, 1, 1))

    def test_unenforced_below_two_gib_stops_immediately(self):
        self.mem.write_text("MemAvailable: 2097151 kB\n")
        self.assertIn("below 2 GiB", self.invoke(expected=2).stderr)
        self.assertFalse((self.state / "deferrals.json").exists())

    def test_psi_kind_and_missing_or_invalid_measurements(self):
        read = self.runner["psi"]
        source = self.root / "memory"
        source.write_text("some avg10=80.12 avg60=0\nfull avg60=0 avg10=2.00 total=14\n")
        self.assertEqual(read(source, "some"), 80.12)
        self.assertEqual(read(source, "full"), 2)
        for raw in ("some avg10=20", "full avg10=nan", "full avg10=-1", "full avg10=101", "full"):
            source.write_text(raw)
            self.assertIsNone(read(source, "full"))
        source.unlink()
        self.assertIsNone(read(source, "full"))

    def test_two_samples_must_share_a_pressure_condition_even_with_cgroups(self):
        gate = self.runner["pressure_gate"]
        for memory, io, available, reasons in [
            ([2, 2], [0, 0], [4096, 4096], ["memory_full_avg10"]),
            ([0, 0], [10, 10], [4096, 4096], ["io_full_avg10"]),
            ([2, 0], [0, 10], [4096, 4096], []),
            ([None, 20], [None, None], [4095, 4096], []),
            ([1.99, 1.99], [9.99, 9.99], [4096, 4096], []),
            ([2, 2], [10, 10], [4095, 4095], ["mem_available_mb", "memory_full_avg10", "io_full_avg10"]),
        ]:
            with self.subTest(memory=memory, io=io, available=available):
                budget = {"memory_enforced": True}
                observed = []
                values = {"cpu": iter([100, 100]), "memory": iter(memory), "io": iter(io)}

                def read(path, kind):
                    observed.append((path.name, kind))
                    return next(values[path.name])

                with (patch.dict(gate.__globals__, psi=read, available_memory_mb=iter(available).__next__),
                      patch("time.sleep") as sleep):
                    self.assertCountEqual(gate(budget), reasons)
                self.assertEqual(observed, [("cpu", "some"), ("memory", "full"), ("io", "full")] * 2)
                self.assertEqual([s["memory_full_avg10"] for s in budget["pressure"]], memory)
                sleep.assert_called_once_with(2)
