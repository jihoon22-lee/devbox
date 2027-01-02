import fcntl
import json
import os
import runpy
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[2]
RUNNER = ROOT / 'scripts/verify-resources.py'

class VerificationLocks(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name)
        subprocess.run(['git', 'init', '-q', self.root], check=True)
        self.state = self.root / '.git/devbox-verification'
        self.state.mkdir()
        self.env = {k: v for k, v in os.environ.items() if not k.startswith('DEVBOX_VERIFY_')}
        self.env.update(DEVBOX_VERIFY_CGROUP='off', DEVBOX_VERIFY_WAIT_SECONDS='0.3')

    def run_child(self, *options, cwd=None):
        return subprocess.run([sys.executable, str(RUNNER), *options, '--', sys.executable, '-c',
                               'from pathlib import Path; Path("child").touch()'], cwd=cwd or self.root,
                              env=self.env, capture_output=True, check=False, text=True, timeout=5)

    def hold(self, name='lock'):
        lock = (self.state / name).open('w')
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        self.addCleanup(lock.close)
        return lock

    def test_wait_timeout_never_launches_child(self):
        self.hold()
        result = self.run_child('--wait')
        self.assertEqual(result.returncode, 75, result.stderr)
        self.assertIn('검사 대기 초과', result.stderr)
        self.assertFalse((self.root / 'child').exists())

    def test_wait_runs_after_release(self):
        lock = self.hold()
        timer = threading.Timer(0.1, lambda: fcntl.flock(lock, fcntl.LOCK_UN))
        timer.start()
        self.addCleanup(timer.join)
        result = self.run_child('--wait')
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue((self.root / 'child').exists())

    def test_named_and_unlocked_reports_preserve_default_report(self):
        self.hold()
        report = self.state / 'latest.json'
        report.write_text('preserve')
        with ThreadPoolExecutor(max_workers=2) as workers:
            results = list(workers.map(lambda options: self.run_child(*options),
                                      [('--lock', 'windows-acceptance'), ('--no-lock',), ('--no-lock',)]))
        for result in results:
            self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(report.read_text(), 'preserve')
        reports = list(self.state.glob('run-*.json'))
        self.assertEqual(len(reports), 3)
        self.assertTrue(all(json.loads(path.read_text())['exit_code'] == 0 for path in reports))

    def test_default_and_named_contention_and_invalid_options_launch_nothing(self):
        self.hold()
        self.hold('windows-acceptance.lock')
        for options, expected in [((), 75), (('--lock', 'windows-acceptance'), 75),
                                  (('--no-lock', '--wait'), 2), (('--no-lock', '--lock', 'x'), 2),
                                  (('--lock', '../escape'), 2), (('--lock', ''), 2)]:
            result = self.run_child(*options)
            self.assertEqual(result.returncode, expected, result.stderr)
            self.assertFalse((self.root / 'child').exists())

    def test_wait_deadline_cannot_exceed_one_hour_or_be_nonpositive(self):
        for deadline in ['0', '-1', '3601', 'nan', 'inf']:
            self.env['DEVBOX_VERIFY_WAIT_SECONDS'] = deadline
            self.assertEqual(self.run_child('--wait').returncode, 2)
            self.assertFalse((self.root / 'child').exists())

    def test_wrappers_forward_once_and_full_checks_cannot_skip_common_lock(self):
        scripts = self.root / 'scripts'
        scripts.mkdir()
        for name in ['check.sh', 'e2e.sh', 'dogfood.sh', 'verify-entry.sh']:
            (scripts / name).write_bytes((ROOT / 'scripts' / name).read_bytes())
        (self.root / '.cargo').mkdir()
        (self.root / '.cargo/env').touch()
        stub = self.root / 'python3'
        stub.write_text('#!/bin/sh\nprintf "%s\\n" "$@" > "$HOME/args"\n')
        stub.chmod(0o700)
        env = dict(self.env, HOME=str(self.root), PATH=str(self.root) + os.pathsep + self.env['PATH'])
        for entry, options, expected in [
            ('check', [], ['scripts/verify-resources.py', '--wait', '--', 'bash', 'scripts/check-inner.sh']),
            ('e2e', ['--wait', '--', 'runs.spec.ts'], ['scripts/verify-resources.py', '--wait', '--wait', '--', 'pnpm', '--filter', 'app', 'exec', 'playwright', 'test', 'runs.spec.ts']),
            ('dogfood', ['fixture'], ['scripts/dogfood.py', 'fixture']),
            ('dogfood', ['--wait', '--lock', 'windows-acceptance', '--', 'fixture'], ['scripts/verify-resources.py', '--wait', '--lock', 'windows-acceptance', '--', 'python3', 'scripts/dogfood.py', 'fixture']),
        ]:
            result = subprocess.run(['bash', str(scripts / f'{entry}.sh'), *options], env=env, capture_output=True, check=False)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual((self.root / 'args').read_text().splitlines(), expected)
        for entry in ['check', 'e2e']:
            for options in [('--no-lock',), ('--lock', 'windows-acceptance')]:
                (self.root / 'args').unlink(missing_ok=True)
                result = subprocess.run(['bash', str(scripts / f'{entry}.sh'), *options], env=env, capture_output=True, check=False)
                self.assertEqual(result.returncode, 2)
                self.assertFalse((self.root / 'args').exists())

    def test_limits_exit_and_metrics(self):
        probe = '''
import os
assert len(os.sched_getaffinity(0)) <= 4
assert os.getpriority(os.PRIO_PROCESS, 0) >= 10
assert os.environ['CARGO_BUILD_JOBS'] == '2'
assert os.environ['RUST_TEST_THREADS'] == '2'
assert os.environ['VITEST_MAX_WORKERS'] == '2'
print('enforced=' + os.environ['DEVBOX_VERIFY_MEMORY_ENFORCED'])
raise SystemExit(7)
'''
        result = subprocess.run([sys.executable, str(RUNNER), '--', sys.executable, '-c', probe], cwd=self.root,
                                env={k: v for k, v in self.env.items() if not k.startswith('DEVBOX_VERIFY_')}, capture_output=True, check=False)
        self.assertEqual(result.returncode, 7, result.stdout + result.stderr)
        report = json.loads((self.state / 'latest.json').read_text())
        self.assertEqual(report['exit_code'], 7)
        self.assertIn(f'enforced={int(report["budget"]["memory_enforced"])}', result.stdout.decode().splitlines())
        self.assertIn('sampled_group_rss_peak_bytes', report)

    def test_common_dir_lock_is_nonblocking(self):
        subprocess.run(['git', '-C', self.root, '-c', 'user.name=Fixture', '-c', 'user.email=fixture@example.invalid', 'commit', '--allow-empty', '-qm', 'fixture'], check=True)
        linked = self.root / 'linked'
        subprocess.run(['git', '-C', self.root, 'worktree', 'add', '-q', '--detach', str(linked)], check=True)
        self.hold()
        result = self.run_child(cwd=linked)
        self.assertEqual(result.returncode, 75, result.stderr)
        self.assertFalse((linked / 'child').exists())

    def test_low_available_memory_fails_closed_when_cgroup_unavailable(self):
        meminfo = self.root / 'meminfo'
        self.env['DEVBOX_VERIFY_MEMINFO_PATH'] = str(meminfo)
        for content, expected_text in [
            ('MemTotal:       16384000 kB\nMemAvailable:    2096128 kB\n', '2 GiB'),  # 2047 MiB
            ('MemTotal:       16384000 kB\nMemAvailable:    4096 MB\n', 'Unrecognized MemAvailable'),
            ('MemTotal:       16384000 kB\n', 'MemAvailable not found'),
        ]:
            meminfo.write_text(content)
            result = self.run_child()
            self.assertEqual(result.returncode, 2)
            self.assertIn(expected_text, result.stderr)
            self.assertFalse((self.root / 'child').exists())
        meminfo.write_text('MemTotal:       16384000 kB\nMemAvailable:    2097152 kB\n')  # exactly 2048 MiB
        result = self.run_child()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue((self.root / 'child').exists())

    def test_run_reports_are_pruned_to_bounded_count(self):
        for i in range(25):
            path = self.state / f'run-{i:032x}.json'
            path.write_text('{"exit_code": 0}\n')
            os.utime(path, (1000 + i, 1000 + i))
        result = self.run_child('--no-lock')
        self.assertEqual(result.returncode, 0, result.stderr)
        remaining = {p.name for p in self.state.glob('run-*.json')}
        self.assertEqual(len(remaining), 20)
        for i in range(6):
            self.assertNotIn(f'run-{i:032x}.json', remaining)
        for i in range(6, 25):
            self.assertIn(f'run-{i:032x}.json', remaining)


class CheckTempDir(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        self.temp = self.root / 'parent' / 'tmp'
        self.temp.mkdir(parents=True)
        self.other = self.root / 'other'
        self.other.mkdir()
        self.boundary = self.root.parent

    def check_children(self, expected):
        main = runpy.run_path(str(ROOT / 'scripts/check-inner.py'))['main']
        used = {}
        stat = Path.stat

        def device(path, *args, **kwargs):
            if path == self.boundary:
                return SimpleNamespace(st_dev=-1)
            return stat(path, *args, **kwargs)

        def capture(command, *, env=None, **_):
            used[tuple(command)] = (os.environ if env is None else env).get('TMPDIR')
            raise OSError('stub all children')

        with (patch.dict(os.environ, TMPDIR=str(self.temp)),
              patch.dict(main.__globals__, FALLBACK_TMP=self.other),
              patch.object(Path, 'stat', device), patch.object(subprocess, 'Popen', capture),
              patch.object(signal, 'signal'), patch('builtins.print')):
            self.assertEqual(main(), 1)
            self.assertEqual(os.environ['TMPDIR'], str(self.temp))
        workspace, = [c for c in used if c[:3] == ('cargo', 'test', '--workspace')]
        self.assertEqual(used.pop(workspace), str(expected))
        self.assertEqual(set(used.values()), {str(self.temp)})

    def test_only_workspace_tests_move_out_of_a_repository(self):
        (self.temp.parent / '.git').touch()
        self.check_children(self.other)
        self.boundary = self.temp.parent
        self.check_children(self.temp)

    def test_unset_tmpdir_uses_linux_default_even_with_temp_set(self):
        choose = runpy.run_path(str(ROOT / 'scripts/check-inner.py'))['workspace_env']
        with (patch.dict(os.environ, TEMP=str(self.temp)),
              patch.dict(choose.__globals__, FALLBACK_TMP=self.other, under_git=lambda p: p == Path('/tmp'))):
            os.environ.pop('TMPDIR', None)
            self.assertEqual(choose()['TMPDIR'], str(self.other))
            self.assertNotIn('TMPDIR', os.environ)

    def test_resolves_temp_links_and_counts_a_dangling_git_link(self):
        (self.temp / '.git').symlink_to('absent')
        alias = self.root / 'link'
        alias.symlink_to(self.temp)
        self.temp = alias
        self.check_children(self.other)

    def test_keeps_clean_temp_or_an_unusable_fallback(self):
        self.check_children(self.temp)
        (self.temp / '.git').mkdir()
        with patch.object(os, 'access', return_value=False):
            self.check_children(self.temp)
        (self.other / '.git').mkdir()
        self.check_children(self.temp)
        self.other = self.root / 'missing'
        self.check_children(self.temp)


class CheckSequence(unittest.TestCase):
    before = (
        'python3 -B -m unittest discover -s scripts/tests',
        'python3 -B -m unittest discover -s xtask/tests',
        'python3 -B -m unittest discover -s acceptance/harness',
        'bash scripts/banned-words.sh',
        'pnpm exec biome ci .',
    )
    rust = (
        'cargo fmt --all --check',
        'cargo fmt --manifest-path app/src-tauri/Cargo.toml --check',
        'cargo test --manifest-path app/src-tauri/Cargo.toml --locked --lib core:: -- --test-threads=2',
        'cargo clippy --workspace --all-targets --locked -- -D warnings',
        'cargo test --workspace --locked --no-fail-fast -- --test-threads=2',
        'cargo run -q -p xtask -- gen-ts --check',
    )
    frontend = tuple('pnpm --filter app ' + stage for stage in ('typecheck', 'test', 'build'))
    e2e = 'pnpm --filter app exec playwright test'
    commands = before + rust + frontend + (e2e,)
    check = ('/bin/bash', str(ROOT / 'scripts/check-inner.sh'))

    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.env = dict(os.environ, PATH=str(self.root), TMPDIR=str(self.root),
                        CHECK_PYTHON=sys.executable, DEVBOX_VERIFY_MEMORY_ENFORCED='1', RUST_TEST_THREADS='2')
        self.env.pop('UPDATE_REVIEW_CONTRACT', None)
        self.env.pop('DEVBOX_VERIFY_LOCAL', None)
        for tool in ('dirname', 'git', 'head', 'seq', 'sleep', 'tr'):
            (self.root / tool).symlink_to(shutil.which(tool))
        for command in ['cargo', 'pnpm', 'python3', 'bash']:
            stub = self.root / command
            stub.write_text(r'''#!/bin/sh
# Exercise the real scheduler, stubbing only its child checks.
if [ "${2##*/}" = check-inner.py ]; then exec "$CHECK_PYTHON" "$@"; fi
command="${0##*/} $*"
echo "start $command" >> events
echo "stdout $command"
echo "stderr $command" >&2
case "$command" in
    'cargo clippy '*) own=rust; peer=frontend ;;
    'pnpm --filter app test') own=frontend; peer=rust ;;
esac
if [ -n "$own" ] && [ "$SCENARIO" != serial ]; then
    if [ "$SCENARIO" = output ]; then
        printf '%s ' "$own"
        head -c 524288 /dev/zero | tr '\000' a
        printf '%s ' "$own" >&2
        head -c 524288 /dev/zero | tr '\000' b >&2
    fi
    if [ "$SCENARIO" = interrupt ]; then
        exec "$CHECK_PYTHON" -c '
import os, signal, sys, time
from pathlib import Path
def stop(*_):
    time.sleep(0.15)
    print("cleaned", sys.argv[1], file=sys.stderr)
    sys.exit(0)
signal.signal(signal.SIGINT, stop)
signal.signal(signal.SIGTERM, stop)
Path(sys.argv[1]).write_text(str(os.getpid()))
time.sleep(15)
' "$own"
    fi
    echo "$$" > "$own"
    for i in $(seq 1 300); do
        if [ -s "$peer" ]; then break; fi
        sleep 0.01
    done
    if [ "$SCENARIO" = output ]; then
        printf ' %s\n' "$own"
        printf ' %s\n' "$own" >&2
    fi
    if [ ! -s "$peer" ]; then echo "no overlap with $peer" >&2; exit 23; fi
fi
echo "end $command" >> events
case "$SCENARIO:$command" in
    fail:*biome*|fail:*gen-ts*|fail:*clippy*|fail:*typecheck|fail:*playwright*) exit 17 ;;
    killed:*'app test') kill -KILL "$$" ;;
esac
''')
            stub.chmod(0o700)

    def run_checks(self, scenario, expected, args=None):
        result = subprocess.run(args or self.check, cwd=self.root, env=dict(self.env, SCENARIO=scenario),
                                capture_output=True, check=False, text=True, timeout=12)
        self.assertEqual(result.returncode, expected, result.stderr)
        events = (self.root / 'events').read_text().splitlines()
        self.assertCountEqual(events, self.sequence(self.commands))
        for commands in (self.rust, self.frontend):
            lane = self.sequence(self.before + commands + (self.e2e,))
            self.assertEqual([event for event in events if event in lane], lane)
        stdout, stderr = result.stdout.splitlines(), result.stderr.splitlines()
        for command in self.commands:
            self.assertIn('stdout ' + command, stdout)
            self.assertIn('stderr ' + command, stderr)
        return result, events

    def sequence(self, commands):
        return [f'{event} {command}' for command in commands for event in ('start', 'end')]

    def test_check_overlaps_rust_and_frontend_then_joins_before_e2e(self):
        _, events = self.run_checks('overlap', 0)
        for first, other in [(self.rust[3], self.frontend[1]), (self.frontend[1], self.rust[3])]:
            self.assertLess(events.index('start ' + first), events.index('end ' + other))

    def test_check_collects_failures_and_does_not_reenter_supervisor(self):
        result, _ = self.run_checks('fail', 1)
        failures = [self.before[-1], self.rust[3], self.rust[-1], self.frontend[0], self.e2e]
        self.assertEqual([line for line in result.stderr.splitlines() if line.startswith('Failed: ')],
                         ['Failed: ' + command for command in failures])

    def test_parallel_output_keeps_split_and_large_lines_whole(self):
        keep = self.root / 'tmp-mine'
        keep.write_text('preserve')
        result, _ = self.run_checks('output', 0)
        for name in ('rust', 'frontend'):
            for text, unit in ((result.stdout, 'a'), (result.stderr, 'b')):
                self.assertTrue(name + ' ' + unit * 524288 + ' ' + name in text.splitlines())
        self.assertEqual(list(self.root.glob('tmp*')), [keep])
        self.assertEqual(keep.read_text(), 'preserve')

    def test_killed_frontend_command_cannot_pass(self):
        result, _ = self.run_checks('killed', 1)
        self.assertIn('Failed: ' + self.frontend[1], result.stderr.splitlines())

    def test_missing_tool_cannot_pass_or_skip_other_checks(self):
        (self.root / 'cargo').unlink()
        result = subprocess.run(self.check, cwd=self.root, env=dict(self.env, SCENARIO='serial'),
                                capture_output=True, check=False, text=True, timeout=5)
        self.assertEqual(result.returncode, 1, result.stderr)
        failures = [line for line in result.stderr.splitlines() if line.startswith('Failed: ')]
        self.assertEqual(failures, ['Failed: ' + command for command in self.rust])
        self.assertEqual((self.root / 'events').read_text().splitlines(),
                         self.sequence(self.before + self.frontend + (self.e2e,)))

    def test_local_mode_never_overlaps_frontend_and_rust(self):
        self.env.update(DEVBOX_VERIFY_LOCAL='1')
        _, events = self.run_checks('serial', 0)
        self.assertEqual(events, self.sequence(self.commands))

    def test_shared_review_fixture_update_must_wait_for_rust(self):
        self.env.update(UPDATE_REVIEW_CONTRACT='1')
        _, events = self.run_checks('serial', 0)
        self.assertEqual(events, self.sequence(self.commands))

    def test_supervisor_without_cgroup_forces_serial_even_with_inherited_marker(self):
        subprocess.run(['git', 'init', '-q', self.root], check=True)
        meminfo = self.root / 'meminfo'
        meminfo.write_text('MemAvailable:    2097152 kB\n')
        self.env.update(DEVBOX_VERIFY_CGROUP='off', DEVBOX_VERIFY_TEST_THREADS='2', DEVBOX_VERIFY_MEMINFO_PATH=str(meminfo))
        _, events = self.run_checks('serial', 0, [sys.executable, str(RUNNER), '--', *self.check])
        self.assertEqual(events, self.sequence(self.commands))

    def test_interrupt_at_command_start_boundaries(self):
        for signum in (signal.SIGINT, signal.SIGTERM):
            for during in ('log', 'spawn'):
                with self.subTest(signum=signum, during=during):
                    self.check_command_interrupt(signum, during)

    def check_command_interrupt(self, signum, during):
        main = runpy.run_path(str(ROOT / 'scripts/check-inner.py'))['main']
        handlers, children = {}, []
        popen = subprocess.Popen

        def log(*_args, **_options):
            if during == 'log':
                handlers[signum](signum, None)

        def spawn(_command, **options):
            self.assertEqual(during, 'spawn', 'launched after interruption during the start log')
            # The supervisor signalled the group before this child existed.
            handlers[signum](signum, None)
            child = popen([str(self.root / 'sleep'), '10'], **options)
            children.append(child)
            return child

        with (patch.object(signal, 'signal', handlers.__setitem__), patch('builtins.print', log),
              patch.object(subprocess, 'Popen', spawn)):
            self.assertEqual(main(), 128 + signum)
        self.assertEqual([child.returncode for child in children], [-signum] if during == 'spawn' else [])

    def test_interrupt_cancels_both_lanes_without_starting_e2e(self):
        for signum in (signal.SIGINT, signal.SIGTERM):
            with self.subTest(signum=signum):
                for name in ('rust', 'frontend', 'events'):
                    (self.root / name).unlink(missing_ok=True)
                with subprocess.Popen(self.check, cwd=self.root, env=dict(self.env, SCENARIO='interrupt'),
                                      start_new_session=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE) as child:
                    try:
                        deadline = time.monotonic() + 5
                        markers = [self.root / name for name in ('rust', 'frontend')]
                        while not all(path.exists() and path.stat().st_size for path in markers):
                            if child.poll() is not None or time.monotonic() > deadline:
                                self.fail('Both lanes must start')
                            time.sleep(0.01)
                        os.killpg(child.pid, signum)
                        _, stderr = child.communicate(timeout=4)
                        self.assertEqual(child.returncode, 128 + signum, stderr)
                        self.assertNotIn(self.e2e, (self.root / 'events').read_text())
                        for path in markers:
                            self.assertIn(b'cleaned ' + path.name.encode(), stderr)
                            with self.assertRaises(ProcessLookupError):
                                os.kill(int(path.read_text()), 0)
                    finally:
                        try:
                            os.killpg(child.pid, signal.SIGKILL)
                        except ProcessLookupError:
                            pass
