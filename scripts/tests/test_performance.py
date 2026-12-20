import json
import math
from pathlib import Path
import runpy
import tomllib
import unittest

ROOT = Path(__file__).resolve().parents[2]


class Performance(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.perf = runpy.run_path(str(ROOT / "scripts/performance.py"))

    def test_daemon_allocator_does_not_request_transparent_huge_pages(self):
        # Check the build policy independently of the host kernel's THP mode.
        cli = tomllib.loads((ROOT / "crates/cli/Cargo.toml").read_text())
        self.assertIn("no_thp", cli["dependencies"]["mimalloc"].get("features", []))

    def test_nearest_rank_p95_and_conservative_hosted_policy(self):
        evaluate = self.perf["evaluate"]
        boundary = [0.1] * 95 + [0.3] * 5
        self.assertEqual(evaluate("indent100k", boundary)["status"], "pass")
        tail = evaluate("indent100k", [0.4] * 6 + [0.1] * 94)
        self.assertEqual((tail["p50"], tail["p95"], tail["status"]), (0.1, 0.4, "slow-tail"))
        self.assertEqual(evaluate("indent100k", [0.3] * 100)["status"], "slow")
        self.assertEqual(evaluate("fileScore100k", [51] * 30)["status"], "slow")
        self.assertGreater(evaluate("fileScore100k", [42.61] * 30)["ratioP95"], 2)
        self.assertEqual(evaluate("fileScore100k", [42.607] * 30)["ratioP95"], 2)
        self.assertEqual(evaluate("log32KiB", [0.1] * 100)["status"], "pass")

    def test_missing_repeated_nonfinite_and_incomplete_samples_fail(self):
        for bad in [[], [0.1] * 99, [math.nan] * 100, [-1] * 100, [True] * 100, [math.inf] * 100]:
            with self.assertRaises(ValueError):
                self.perf["evaluate"]("indent100k", bad)
        sample = "test abc ... devbox-metric " + json.dumps({"a": [1]})
        self.assertEqual(self.perf["read_metrics"](sample, {"a"}), {"a": [1]})
        for output in ["", sample + "\n" + sample, "devbox-metric {}", 'devbox-metric {"b": [1]}']:
            with self.assertRaises(ValueError):
                self.perf["read_metrics"](output, {"a"})

    def test_accuracy_is_not_a_timing_warning(self):
        validate = self.perf["accuracy"]
        valid = dict(fileTop5=191, fileRecall=367927, koreanQueries=159, koreanHits=167)
        self.assertEqual(validate(valid), valid)
        for key, value in dict(fileTop5=189, fileRecall=367926, koreanQueries=0, koreanHits=166).items():
            with self.assertRaises(ValueError):
                validate({**valid, key: value})
