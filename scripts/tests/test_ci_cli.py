"""Compare the CI commands with Cargo's targets, including tests/<name>/main.rs."""
from collections import Counter
from contextlib import redirect_stdout
from copy import deepcopy
import io
import json
from pathlib import Path
import re
import runpy
import subprocess
import sys
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "scripts/ci-cli.py"
METADATA = ["cargo", "metadata", "--no-deps", "--offline", "--locked", "--format-version", "1"]
TEST = ["cargo", "test", "-p", "devbox-cli", "--locked", "--no-fail-fast"]
FIXTURE = ["cargo", "build", "-p", "devbox-lsp", "--locked", "--example", "fake_lsp"]


def targets(manifest):
    return next(p["targets"] for p in manifest["packages"] if p["name"] == "devbox-cli")


def values(args, flag):
    return [args[i + 1] for i, arg in enumerate(args) if arg == flag]


class CliChecks(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.manifest = json.loads(subprocess.check_output(METADATA, cwd=ROOT))

    def commands(self, manifest):
        with patch("subprocess.check_output", return_value=json.dumps(manifest)) as metadata:
            commands = runpy.run_path(str(SCRIPT))["commands"]()
        metadata.assert_called_once_with(METADATA)
        return commands

    def check_coverage(self, manifest):
        commands = self.commands(manifest)
        self.assertEqual(set(commands), {"cli-a", "cli-b"})
        selected = {}
        for part, calls in commands.items():
            integration = [args for args in calls if "--test" in args]
            self.assertEqual(len(integration), 1)
            self.assertEqual(integration[0][:len(TEST)], TEST)
            names = values(integration[0], "--test")
            self.assertTrue(names)
            selected[part] = names
            if "lsp" in names:
                self.assertEqual(calls[0], FIXTURE)
            for args in calls:
                if "--test" in args:
                    expected = [arg for name in names for arg in ("--test", name)]
                    self.assertIn(args[len(TEST):], [expected, ["--lib", "--bins", *expected]])
                else:
                    self.assertIn(args, [FIXTURE, TEST + ["--doc"]])
        flat = commands["cli-a"] + commands["cli-b"]
        self.assertEqual(flat.count(FIXTURE), 1)
        for flag in ("--lib", "--bins", "--doc"):
            self.assertEqual(sum(call.count(flag) for call in flat), 1, flag)
        tests = [item["name"] for item in targets(manifest) if item["kind"] == ["test"]]
        a, b = selected["cli-a"], selected["cli-b"]
        self.assertEqual(Counter(a + b), Counter(tests))
        self.assertLessEqual(abs(len(a) - len(b)), 1)
        self.assertNotEqual("chat_reopen" in a, "chat_tools" in a)
        self.assertLessEqual(len(set(a) ^ set(sorted(tests)[::2])), 2)
        return selected

    def test_each_cargo_target_once_with_fixture_and_doctests(self):
        self.check_coverage(self.manifest)

    def test_conversation_cases_share_their_suite_targets(self):
        roots = {item["name"]: Path(item["src_path"]) for item in targets(self.manifest)
                 if item["kind"] == ["test"]}
        # Floors from the standalone suites. A new test need not update a snapshot.
        for suite, cases in (("chat_acp", {"walk": 1, "capabilities": 12}),
                             ("chat_delegation", {"again": 4, "pairs": 1})):
            root = roots[suite]
            body = root.read_text()
            self.assertIn("mod support;", body)
            modules = {name: root.parent / path for path, name in
                       re.findall(r'(?m)^#\[path\s*=\s*"([^"]+)"\]\s*mod\s+(\w+);', body)}
            for name, minimum in cases.items():
                with self.subTest(suite=suite, module=name):
                    self.assertIsNone(roots.get(f"{suite}_{name}"))
                    self.assertIn(name, modules)
                    source = modules[name].read_text()
                    self.assertNotIn("mod support;", source)
                    self.assertGreaterEqual(len(re.findall(r'(?m)^#\[tokio::test\b', source)), minimum)

    def test_new_targets_rebalance_without_an_allowlist_or_metadata_order_dependency(self):
        data = deepcopy(self.manifest)
        items = targets(data)
        template = next(item for item in items if item["kind"] == ["test"])
        items[:] = [item for item in items if item["kind"] != ["test"]]
        for name in ("chat_tools", "aardvark", "lsp", "chat_reopen", "owl"):
            items.append({**template, "name": name})
        expected = self.check_coverage(data)
        self.assertEqual(expected, {"cli-a": ["aardvark", "chat_tools", "owl"], "cli-b": ["chat_reopen", "lsp"]})
        items.reverse()
        self.assertEqual(self.commands(data), self.commands({**data, "packages": data["packages"][::-1]}))
        self.assertEqual(self.check_coverage(data), expected)
        items.append({**template, "name": "chat_settings"})
        self.check_coverage(data)

    def test_unexpected_or_missing_test_targets_fail_closed(self):
        for kind in ("lib", "bin", "test"):
            with self.subTest(kind=kind):
                data = deepcopy(self.manifest)
                items = targets(data)
                items[:] = [item for item in items if item["kind"] != [kind]]
                with self.assertRaises(ValueError):
                    self.commands(data)
        data = deepcopy(self.manifest)
        items = targets(data)
        lib = next(item for item in items if item["kind"] == ["lib"])
        lib["doctest"] = False
        with self.assertRaises(ValueError):
            self.commands(data)
        for kind in ("test", "unknown"):
            data = deepcopy(self.manifest)
            items = targets(data)
            items.append({"kind": [kind], "name": "chat_reopen", "test": True, "doctest": False})
            with self.assertRaises(ValueError):
                self.commands(data)

    def test_failure_cannot_be_hidden_by_a_later_doc_run(self):
        groups = self.commands(self.manifest)
        calls = next(group for group in groups.values() if any("--doc" in command for command in group))
        run = runpy.run_path(str(SCRIPT))["run"]
        seen = []

        def fixture(args):
            seen.append(args)
            return subprocess.CompletedProcess(args, 1 if "--test" in args else 0)

        with patch("subprocess.run", side_effect=fixture), redirect_stdout(io.StringIO()):
            self.assertNotEqual(run(calls), 0)
        self.assertEqual(seen, calls)

    def test_each_matrix_argument_runs_only_its_group_and_requires_the_fixture(self):
        for part, commands in self.commands(self.manifest).items():
            with self.subTest(part=part):
                fixture_failed = FIXTURE in commands
                code = 17 if fixture_failed else 0
                result = subprocess.CompletedProcess([], code)
                with (
                    patch.object(sys, "argv", [str(SCRIPT), part]),
                    patch("subprocess.check_output", return_value=json.dumps(self.manifest)),
                    patch("subprocess.run", return_value=result) as invoked,
                    redirect_stdout(io.StringIO()),
                    self.assertRaises(SystemExit) as stop,
                ):
                    runpy.run_path(str(SCRIPT), run_name="__main__")
                self.assertEqual(stop.exception.code, code)
                self.assertEqual([call.args[0] for call in invoked.call_args_list],
                                 [FIXTURE] if fixture_failed else commands)

    def test_systemd_still_runs_all_owned_ignored_targets_serially(self):
        workflow = (ROOT / ".github/workflows/ci.yml").read_text()
        step = workflow.split("Run owned systemd integration tests\n", 1)[1].split("\n  rust-gate:", 1)[0]
        self.assertIn("systemctl --user show-environment", step)
        self.assertIn("python3 scripts/verify-resources.py -- cargo test --locked -p devbox-cli", step)
        self.assertTrue(step.strip().endswith("-- --ignored --test-threads=1"))
        scheduled = re.findall(r"--test\s+(\S+)", step)
        # Some ignored cases live only in a #[path] module. Fail if a new
        # systemd test has no recognized owner instead of silently skipping it.
        marked = {
            path.resolve() for path in (ROOT / "crates/cli").rglob("*.rs")
            if re.search(r'(?m)^\s*#\[ignore\s*=\s*"[^"]*systemd', path.read_text())
        }
        covered = set()
        required = []
        for target in targets(self.manifest):
            if target["kind"] != ["test"]:
                continue
            path = Path(target["src_path"])
            modules = re.findall(r'(?m)^\s*#\[path\s*=\s*"([^"]+)"\]', path.read_text())
            owned = marked & ({path.resolve()} | {(path.parent / module).resolve() for module in modules})
            if owned:
                covered.update(owned)
                required.append(target["name"])
        self.assertTrue(required)
        self.assertEqual(covered, marked)
        self.assertCountEqual(scheduled, required)
