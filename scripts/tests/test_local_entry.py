"""The local entry uses exactly one supervisor and exposes no arguments in its counters."""
import json
import os
import signal
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]


class LocalEntry(unittest.TestCase):
    def setUp(self):
        home = tempfile.TemporaryDirectory()
        self.addCleanup(home.cleanup)
        self.root = Path(home.name)
        (self.root / "scripts").mkdir()
        (self.root / ".cargo").mkdir()
        (self.root / ".cargo/env").touch()
        shutil.copy(ROOT / "scripts/verify-entry.sh", self.root / "scripts")
        (self.root / 'scripts/verify-resources.py').write_text(
            'import json,sys\nprint(json.dumps(sys.argv[1:]))\n')
        self.env = dict(os.environ, HOME=str(self.root), PATH=f"{self.root}:{os.environ['PATH']}")

    def test_profile_keeps_the_inner_commands_and_never_reacquires_the_lock(self):
        self.assertEqual(json.loads((ROOT / "package.json").read_text())["scripts"].get("verify:local"),
                         "bash scripts/verify-entry.sh local")
        for cmd, args in [
            (["pnpm", "check"], ["--wait", "--", "bash", "scripts/check-inner.sh"]),
            (["pnpm", "--filter", "app", "e2e", "one.spec.ts"],
             ["--wait", "--", "pnpm", "--filter", "app", "exec", "playwright", "test", "one.spec.ts"]),
            (["pnpm", "exec", "biome", "ci", "."], ["--no-lock", "--", "pnpm", "exec", "biome", "ci", "."]),
            (["cargo", "test", "-p", "sample", "--lib", "--", "a b"],
             ["--", "python3", "-B", "scripts/cargo-activity.py", "test", "-p", "sample", "--lib", "--", "a b"]),
            (["pnpm", "--filter", "app", "exec", "vitest", "run"],
             ["--", "pnpm", "--filter", "app", "exec", "vitest", "run"]),
            (["pnpm", "--filter", "app", "exec", "vitest", "run", "src/name.test.ts"],
             ["--no-lock", "--", "pnpm", "--filter", "app", "exec", "vitest", "run", "src/name.test.ts"]),
            (["pnpm", "--filter", "app", "build"], ["--", "pnpm", "--filter", "app", "build"]),
        ]:
            with self.subTest(command=cmd):
                got = subprocess.check_output(["bash", "scripts/verify-entry.sh", "local", "--", *cmd],
                                              cwd=self.root, env=self.env, text=True)
                self.assertEqual(json.loads(got), ["--local", *args])

    def test_local_commands_cannot_override_the_worker_budget(self):
        for cmd in [
            ["cargo", "test", "--lib", "-j2"],
            ["cargo", "test", "--jobs", "4"],
            ["cargo", "test", "--lib", "--", "--test-threads=4"],
            ["pnpm", "--filter", "app", "exec", "vitest", "run", "--maxWorkers=3"],
            ["pnpm", "--filter", "app", "exec", "vitest", "run", "--max-workers", "4"],
            ["pnpm", "--filter", "app", "e2e", "--workers=2"],
            ["pnpm", "run", "verify:local", "cargo", "test"],
        ]:
            with self.subTest(command=cmd):
                result = subprocess.run(["bash", "scripts/verify-entry.sh", "local", "--", *cmd],
                                        cwd=self.root, env=self.env, capture_output=True, check=False)
                self.assertEqual(result.returncode, 2)
                self.assertEqual(result.stdout, b"")

    def test_descendant_holding_stdout_cannot_delay_cleanup(self):
        subprocess.run(["git", "init", "-q"], cwd=self.root, check=True)
        fake = self.root / "cargo"
        fake.write_text("#!/bin/sh\nsleep 15 2>/dev/null &\necho -n ready\n")
        fake.chmod(0o700)
        cmd = [sys.executable, "-B", ROOT / "scripts/cargo-activity.py", "test"]
        with subprocess.Popen(cmd, cwd=self.root, env=self.env, start_new_session=True,
                              stdout=subprocess.PIPE, stderr=subprocess.PIPE) as proc:
            try:
                out, err = proc.communicate(timeout=2)
                self.assertEqual(out, b"ready")
                self.assertEqual(proc.returncode, 0, err)
            finally:
                try:
                    os.killpg(proc.pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass

    def test_activity_counts_builds_without_recording_arguments_or_swallowing_test_output(self):
        subprocess.run(["git", "init", "-q"], cwd=self.root, check=True)
        fake = self.root / "cargo"
        fake.write_text("""#!/bin/sh
test "$2" = --message-format=json-render-diagnostics || exit 2
echo '{"reason":"compiler-artifact","fresh":true}'
if [ "$1" = test ]; then
    echo '{"reason":"compiler-artifact","fresh":false}'
fi
echo '{"reason":"build-finished","success":true}'
echo '{"reason":"test-owned","fresh":false}'
echo done
exit 3
""")
        fake.chmod(0o700)
        for mode in ["run", "test"]:
            result = subprocess.run([sys.executable, "-B", ROOT / "scripts/cargo-activity.py", mode, "private-input"],
                                    env=self.env, cwd=self.root, capture_output=True, text=True)
            self.assertEqual(result.returncode, 3, result.stderr)
            self.assertEqual(result.stdout, '{"reason":"test-owned","fresh":false}\ndone\n')
        log = (self.root / ".git/devbox-verification/cargo.jsonl").read_text()
        self.assertNotIn("private-input", log)
        self.assertEqual([json.loads(row)["status"] for row in log.splitlines()], ["fresh", "compiled"])
