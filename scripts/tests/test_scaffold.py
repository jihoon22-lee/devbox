import os
from pathlib import Path
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]

class ScaffoldScripts(unittest.TestCase):
    def test_banned_words_detects_string_even_with_router_identifier(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / 'scripts').mkdir()
            (root / 'app/src').mkdir(parents=True)
            script = root / 'scripts/banned-words.sh'
            script.write_bytes((ROOT / 'scripts/banned-words.sh').read_bytes())
            source = root / 'app/src/View.tsx'
            source.write_text('const routerLabel = "Workbench";\n')
            self.assertEqual(subprocess.run(['bash', str(script)], capture_output=True).returncode, 1)
            source.write_text('import { createRoute } from "@tanstack/react-router";\nconst label = "연결";\n')
            self.assertEqual(subprocess.run(['bash', str(script)], capture_output=True).returncode, 0)
            (root / 'app/src/View.test.tsx').write_text('const label = "Workbench";\n')
            self.assertEqual(subprocess.run(['bash', str(script)], capture_output=True).returncode, 0)
            for text, expected in [
                ('const identity = `${target}:${generation}:${state}`;', 0),
                ('const label = `generation ${count}`;', 1),
                ('const label = `${"generation"}`;', 1),
                ('const label = "it\\\"s generation";', 1),
                ('const label = "${generation}";', 1),
                (r'const label = `\${generation}`;', 1),
                (r'const identity = `\\${generation}`;', 0),
            ]:
                with self.subTest(text=text):
                    source.write_text(text + '\n')
                    self.assertEqual(subprocess.run(['bash', str(script)], capture_output=True).returncode, expected)

    def test_sweep_never_removes_external_cache(self):
        with tempfile.TemporaryDirectory() as directory:
            cache = Path(directory) / 'shared-cache'
            cache.mkdir()
            artifact = cache / 'artifact'
            artifact.write_text('preserve')
            for args, expected in [([str(cache)], 2), ([], 0)]:
                result = subprocess.run(['bash', str(ROOT / 'scripts/sweep.sh'), *args], capture_output=True)
                self.assertEqual(result.returncode, expected)
                self.assertEqual(artifact.read_text(), 'preserve')

class WorkflowScope(unittest.TestCase):
    def run_scope(self, root, base, event="pull_request", path=None, ref="refs/heads/main"):
        for workflow in ['ci', 'windows']:
            self.assertIn('run: bash scripts/ci-scope.sh', (ROOT / f'.github/workflows/{workflow}.yml').read_text())
        script = (ROOT / 'scripts/ci-scope.sh').read_text()
        output = root / "output"
        output.unlink(missing_ok=True)
        env = dict(os.environ, BASE=base, EVENT=event, GITHUB_REF=ref, RUNNER_TEMP=str(root), GITHUB_OUTPUT=str(output))
        if path is not None:
            env["PATH"] = str(path) + os.pathsep + env["PATH"]
        result = subprocess.run(["bash", "-eo", "pipefail", "-c", script], cwd=root, env=env, capture_output=True)
        return result, output.read_text() if output.exists() else ""

    def git(self, root, *args):
        return subprocess.check_output(["git", "-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid", *args], cwd=root).decode().strip()

    def test_rename_classification_uses_actual_workflow(self):
        for source, target, expected in [("scripts/check.sh", "docs/check.md", "true"), ("docs/old.md", "docs/new.md", "false"), *[(doc, doc, "true" if doc in ("docs/config.md", "THIRD_PARTY_NOTICES.md") else "false") for doc in ("docs/config.md", "docs/guide/config.md", "THIRD_PARTY_NOTICES.md", "docs/THIRD_PARTY_NOTICES.md", "README.md", "SECURITY.md", "docs/ui-terms.md", "docs/adr/0016-personal-security-scope.md", "docs/superpowers/plans/2026-10-08-devbox-v1/PROGRESS.md")]]:
            with self.subTest(source=source), tempfile.TemporaryDirectory() as directory:
                root = Path(directory)
                self.git(root, "init", "-q")
                old = root / source
                old.parent.mkdir(parents=True, exist_ok=True)
                old.write_text("fixture\n")
                self.git(root, "add", ".")
                self.git(root, "commit", "-qm", "fixture")
                base = self.git(root, "rev-parse", "HEAD")
                new = root / target
                new.parent.mkdir(parents=True, exist_ok=True)
                old.rename(new) if new != old else old.write_text("edited\n")
                self.git(root, "add", "-A")
                self.git(root, "commit", "-qm", "rename")
                result, output = self.run_scope(root, base)
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(output, f"code={expected}\n")

    def test_bad_baseline_and_grep_errors_fail_closed(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            self.git(root, "init", "-q")
            (root / "README.md").write_text("fixture\n")
            self.git(root, "add", ".")
            self.git(root, "commit", "-qm", "fixture")
            base = self.git(root, "rev-parse", "HEAD")
            for invalid in ["", "bad-base", "a" * 40]:
                result, output = self.run_scope(root, invalid)
                self.assertNotEqual(result.returncode, 0)
                self.assertEqual(output, "")
            for event, initial in [("workflow_dispatch", ""), ("push", "0" * 40)]:
                result, output = self.run_scope(root, initial, event)
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(output, "code=true\n")
            fake_bin = root / "bin"
            fake_bin.mkdir()
            grep = fake_bin / "grep"
            grep.write_text("#!/usr/bin/env bash\nexit 2\n")
            grep.chmod(0o700)
            result, output = self.run_scope(root, base, path=fake_bin)
            self.assertNotEqual(result.returncode, 0)
            self.assertEqual(output, "")

    def test_stale_docs_pr_non_ascii_doc_and_tag_push_scope(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            self.git(root, "init", "-q")
            (root / "README.md").write_text("base\n")
            self.git(root, "add", ".")
            self.git(root, "commit", "-qm", "base")
            base = self.git(root, "rev-parse", "HEAD")
            self.git(root, "checkout", "-qb", "docs-pr")
            doc = root / "docs" / "한글-문서.md"
            doc.parent.mkdir(parents=True, exist_ok=True)
            doc.write_text("docs only\n")
            self.git(root, "add", ".")
            self.git(root, "commit", "-qm", "docs")
            pr_head = self.git(root, "rev-parse", "HEAD")
            self.git(root, "checkout", "-q", "-")
            (root / "scripts").mkdir(exist_ok=True)
            (root / "scripts/app.sh").write_text("echo code\n")
            self.git(root, "add", ".")
            self.git(root, "commit", "-qm", "main code")
            advanced_base = self.git(root, "rev-parse", "HEAD")
            self.git(root, "checkout", "-q", pr_head)
            result, output = self.run_scope(root, advanced_base, event="pull_request", ref="refs/pull/1/merge")
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(output, "code=false\n")
            result, output = self.run_scope(root, base, event="push", ref="refs/tags/v1.0.2")
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(output, "code=true\n")

    def test_ci_and_scripts_budget(self):
        tracked = [
            p for p in subprocess.check_output(
                ["git", "-C", str(ROOT), "ls-files", "-z", ".github", "scripts"], text=True
            ).split("\0") if p
        ]
        operational = [p for p in tracked if not p.startswith("scripts/tests/")]
        lines = sum(len((ROOT / p).read_text(encoding="utf-8").splitlines()) for p in operational)
        workflows = [p for p in tracked if p.startswith(".github/workflows/") and p.endswith((".yml", ".yaml"))]
        self.assertLessEqual(lines, 2000, f".github + scripts(excluding scripts/tests) = {lines} > 2000")
        self.assertLessEqual(len(workflows), 3, f"workflows = {len(workflows)} > 3")

    def test_acceptance_suite_checks_out_its_historical_baseline(self):
        workflow = (ROOT / ".github/workflows/ci.yml").read_text()
        rust_job = workflow.split("\n  rust:\n", 1)[1].split("\n  workspace-tests:\n", 1)[0]
        checkout = rust_job.split("uses: actions/checkout@", 1)[1].split("\n      - ", 1)[0]
        self.assertIn("fetch-depth: 0", checkout)
        self.assertIn("-m unittest discover -s acceptance/harness", rust_job)

    def test_linux_ci_runs_owned_systemd_integration_targets(self):
        workflow = (ROOT / '.github/workflows/ci.yml').read_text()
        step = workflow.split('Run owned systemd integration tests', 1)[-1].split('      - ', 1)[0]
        self.assertIn('--ignored', step)
        self.assertIn('--test-threads=1', step)
        # Each top-level Rust integration file is its own cargo test binary.
        for path in (ROOT / 'crates/cli/tests').glob('*.rs'):
            if 'needs systemd user' in path.read_text() or 'needs owned systemd user' in path.read_text():
                self.assertIn('--test ' + path.stem + ' ', step.replace('\n', ' ') + ' ', path.name)

    def test_workflows_cache_targets_parallelize_pr_windows_and_run_python_suites(self):
        ci = (ROOT / '.github/workflows/ci.yml').read_text()
        win = (ROOT / '.github/workflows/windows.yml').read_text()
        for name, text in [('ci.yml', ci), ('windows.yml', win)]:
            self.assertIn("cancel-in-progress: ${{ github.event_name == 'pull_request' }}", text, name)
        self.assertIn('app/src-tauri', ci.split('rust-cache@v2')[1].split('run:')[0])
        self.assertIn('unittest discover -s xtask/tests', ci)
        self.assertIn('unittest discover -s acceptance/harness', ci)
        self.assertIn('app/src-tauri -> target/prod', win)
        self.assertIn('app/src-tauri -> target/accept', win)
        self.assertIn('  windows-verify:\n', win)
        verify_job = win.split('  windows-verify:\n')[1].split('  windows:\n')[0]
        verify_needs = next(line.strip() for line in verify_job.splitlines() if line.strip().startswith('needs:'))
        self.assertEqual(verify_needs, 'needs: changes')
        self.assertNotIn('download-artifact', verify_job)
        windows_job = win.split('  windows:\n')[1].split('  release:\n')[0]
        self.assertIn('if: always()', windows_job)
        self.assertIn("needs.linux-bin.result != 'success'", windows_job)

if __name__ == '__main__':
    unittest.main()
