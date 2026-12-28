"""Exercise the actual final gate scripts as well as their job dependencies."""
import os
from pathlib import Path
import re
import subprocess
import textwrap
import unittest

ROOT = Path(__file__).resolve().parents[2]


def jobs(name):
    content = (ROOT / ".github/workflows" / name).read_text().split("\njobs:\n", 1)[1]
    pieces = re.split(r"^  ([a-z0-9_-]+):\n", content, flags=re.M)
    return dict(zip(pieces[1::2], pieces[2::2]))


def shell_after(job, step):
    lines = job.split(step, 1)[1].split("        run: |\n", 1)[1]
    return textwrap.dedent(lines.split("\n      - ", 1)[0])


class CiGates(unittest.TestCase):
    def test_changes_checkout_keeps_history_and_only_materializes_gate_inputs(self):
        for name, inputs in {
            "ci.yml": ["/.github/workflows/"],
            "windows.yml": ["/scripts/release.py", "/scripts/dogfood.py", "/Cargo.toml",
                            "/app/package.json", "/app/src-tauri/Cargo.toml", "/app/src-tauri/tauri.conf.json"],
        }.items():
            with self.subTest(workflow=name):
                job = jobs(name)["changes"]
                checkout = job.split("uses: actions/checkout@v4\n", 1)[1].split("\n      - ", 1)[0]
                self.assertIn("sparse-checkout-cone-mode: false\n", checkout)
                self.assertIn("fetch-depth: 0\n", checkout)
                self.assertNotIn("filter:", checkout)  # checkout's sparse mode selects blob:none
                paths = checkout.split("sparse-checkout: |\n", 1)[1].split()
                self.assertCountEqual(paths, ["/scripts/ci-scope.sh", *inputs])
                self.assertIn("timeout-minutes: 5\n", job)
                self.assertIn("run: bash scripts/ci-scope.sh", job)
                self.assertNotIn("continue-on-error", job)
                if name == "windows.yml":
                    self.assertIn("ref: ${{ env.SOURCE_SHA }}\n", checkout)
                    self.assertIn("run: python3 scripts/release.py\n", job)
                else:
                    self.assertNotIn("ref:", checkout)
                    self.assertIn("uses: docker://rhysd/actionlint:", job)

    def check_gate(self, body, variables, *, require_skips=True):
        def passes(**values):
            env = dict(PATH=os.environ["PATH"], SCOPE="success", CODE="true",
                       **{key: "success" for key in variables})
            env.update(values)
            return subprocess.run(["bash", "-eo", "pipefail", "-c", body],
                                  env=env, capture_output=True).returncode == 0
        self.assertTrue(passes())
        self.assertTrue(passes(CODE="false", **{key: "skipped" for key in variables}))
        self.assertFalse(passes(CODE=""))
        skipped = {key: "skipped" for key in variables}
        for result in ("failure", "cancelled", "skipped", ""):
            self.assertFalse(passes(SCOPE=result))
            self.assertFalse(passes(SCOPE=result, CODE="false", **skipped))
        for key in variables if require_skips else ():
            for result in ("success", "failure", "cancelled", ""):
                self.assertFalse(passes(CODE="false", **{**skipped, key: result}))
        for job in variables:
            for result in ("failure", "cancelled", "skipped", ""):
                with self.subTest(job=job, result=result):
                    self.assertFalse(passes(**{job: result}))

    def test_rust_workspace_requires_all_three_parallel_checks(self):
        ci = jobs("ci.yml")
        work = {"rust": "cargo clippy --workspace", "workspace-tests": "cargo test --workspace --locked --no-fail-fast",
                "systemd-tests": "Run owned systemd integration tests"}
        self.assertTrue(work.keys() <= ci.keys())
        for job, command in work.items():
            self.assertIn("needs: changes\n", ci[job])
            self.assertIn("if: needs.changes.outputs.code == 'true'", ci[job])
            self.assertIn(command, ci[job])
            self.assertNotIn("continue-on-error", ci[job])
        gate = ci["rust-gate"]
        self.assertIn("name: Rust (Cargo workspace)\n", gate)
        self.assertIn("if: always()", gate)
        self.assertIn("needs: [changes, rust, workspace-tests, systemd-tests]", gate)
        self.assertIn("needs: [changes, rust-gate, frontend, e2e]", ci["ci-ok"])
        inputs = {"CHECKS": "rust", "WORKSPACE": "workspace-tests", "SYSTEMD": "systemd-tests"}
        for key, job in inputs.items():
            self.assertIn(key + ": ${{ needs." + job + ".result }}", gate)
        self.check_gate(shell_after(gate, "steps:"), inputs)

    def test_workspace_parts_cover_the_packages_once_and_publish_one_search_report(self):
        job = jobs("ci.yml")["workspace-tests"]
        self.assertIn("fail-fast: false", job)
        self.assertIn("matrix: { part: [agents, cli-a, cli-b, rest] }", job)
        self.assertIn("timeout-minutes: 20", job)
        steps = job.split("\n      - ")
        def only(part, command):
            found = [step for step in steps if command in step]
            self.assertEqual(len(found), 1, command)
            self.assertRegex(found[0], rf"(?m)^ *(?:if: (?:always\(\) && )?)matrix.part == '{part}'$")
            if command.startswith("cargo test"):
                self.assertTrue(found[0].rstrip().endswith(command))
        only("agents", "cargo test -p devbox-agents -p devbox-harness --locked --no-fail-fast")
        self.assertEqual(job.count("cargo test "), 2)
        cli = [step.strip() for step in steps if "scripts/ci-cli.py" in step]
        self.assertEqual(cli, [
            "if: matrix.part == 'cli-a' || matrix.part == 'cli-b'\n"
            "        run: python3 scripts/verify-resources.py -- python3 -B scripts/ci-cli.py ${{ matrix.part }}"
        ])
        only("rest", "cargo test --workspace --locked --no-fail-fast --exclude devbox-agents --exclude devbox-harness --exclude devbox-cli")
        only("agents", "scripts/performance.py --suite search")
        only("agents", "name: performance-search")

    def test_frontend_requires_checks_and_both_shards(self):
        ci = jobs("ci.yml")
        inputs = {"CHECKS": "frontend-checks", "TESTS": "app-tests"}
        gate = ci["frontend"]
        self.assertIn("name: Frontend (pnpm)\n", gate)
        self.assertIn("needs: [changes, frontend-checks, app-tests]", gate)
        self.assertIn("    if: always()\n", gate)
        self.assertIn("SCOPE: ${{ needs.changes.result }}", gate)
        self.assertIn("CODE: ${{ needs.changes.outputs.code }}", gate)
        self.assertNotIn("continue-on-error", gate)
        for key, job in inputs.items():
            self.assertIn(key + ": ${{ needs." + job + ".result }}", gate)
            self.assertIn("needs: changes\n", ci[job])
            self.assertIn("if: needs.changes.outputs.code == 'true'", ci[job])
            self.assertNotIn("continue-on-error", ci[job])
        self.check_gate(shell_after(gate, "steps:"), inputs)
        tests = ci["app-tests"]
        self.assertIn("fail-fast: false", tests)
        self.assertIn("matrix: { shard: [1, 2] }", tests)
        self.assertIn("pnpm --filter app run test --shard=${{ matrix.shard }}/2", tests)
        workflow = "".join(ci.values())
        self.assertEqual(len(re.findall(r"pnpm --filter app (?:run )?test\b", workflow)), 1)
        for command in ("pnpm exec biome ci .", "pnpm --filter app typecheck",
                        "scripts/performance.py --suite ui", "name: performance-ui",
                        "pnpm --filter app build"):
            self.assertEqual(workflow.count(command), 1)
            self.assertIn(command, ci["frontend-checks"])

    def test_windows_and_release_require_musl_tests_and_build(self):
        win = jobs("windows.yml")
        self.assertIn("linux-tests", win.keys())
        for job in ["linux-tests", "linux-bin"]:
            self.assertIn("needs: changes\n", win[job])
            self.assertIn("if: needs.changes.outputs.code == 'true'", win[job])
            self.assertIn('ref: "${{ env.SOURCE_SHA }}"', win[job])
            self.assertNotIn("continue-on-error", win[job])
        self.assertIn("cargo test --locked -p devbox-cli -p devbox-daemon", win["linux-tests"])
        self.assertIn("bash scripts/build-linux.sh release", win["linux-bin"])
        gate = win["windows"]
        self.assertIn("needs: [changes, linux-tests, linux-bin, windows-verify]", gate)
        self.assertEqual(gate.count("MUSL: ${{ needs.linux-tests.result }}"), 2)
        self.assertIn("needs.linux-tests.result == 'success'", win["release"])
        self.check_gate(shell_after(gate, "Fail closed on PR"), ["LINUX", "MUSL", "VERIFY"], require_skips=False)
        self.check_gate(shell_after(gate, "Fail closed on scope"), ["LINUX", "MUSL"], require_skips=False)
