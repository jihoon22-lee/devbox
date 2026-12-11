import validate
from test_s7_support import harness_readme
import agent_observations
from pathlib import Path
from unittest.mock import patch
import agents_live
import common
import contextlib
import daemon_rows
import driver
import evidence
import fixture
import hashlib
import json
import mcp_stdio
import re
import shutil
import subprocess
import tempfile
import time
import unittest
import w1_windows
import wsl_daemon
from test_s7_agent_fakes import FakeWatch, RUN2_PI, TOKEN, sample, screen_pane
from test_s7_support import BASE, C_SHA, Fake, FakeClock, FakeTmux, NONCE, NO_LOCK, answers, completed, matrix, wsl_owned


class FixCleanupChecks(unittest.TestCase):
    """M5: cleanup runs the load_owned checks itself before any removal. M6: recorded parents, removed only when empty."""

    def owned(self, tmp, **extra):
        root = fixture.fixture_root(TOKEN)
        fixture.create_root(root, TOKEN, C_SHA)
        (root / 'P-CL').mkdir()
        evidence = Path(tmp) / 'runs' / 'r1'
        evidence.mkdir(parents=True)
        path = evidence / ('ownership-' + TOKEN + '.json')
        m = {'channel': 'accept', 'token': TOKEN, 'sourceSha': C_SHA, 'fixtureRoot': str(root), 'absentBefore': [], 'absentParentsBefore': [],
             'runIds': [], 'agentIds': [], 'sealedPaths': [], 'createdFiles': [], 'projectPaths': {'P-CL': str(root / 'P-CL')},
             'socketPath': str(Path(tmp) / 'no.sock'), 'mcpProcesses': [], **extra}
        common.dump(path, m)
        return path, m, root

    def env(self, calls, parents=()):
        run = lambda argv, **kw: calls.append(list(argv)) or completed(argv)
        return [patch.object(wsl_owned, 'accept_paths', lambda: []), patch.object(wsl_owned.subprocess, 'run', run),
                patch.object(wsl_owned, 'unit_state', lambda name: {'LoadState': 'not-found', 'ActiveState': 'inactive'}),
                patch.object(wsl_owned, 'accept_runtime_units', lambda: []), patch.object(wsl_owned, 'parent_candidates', lambda: [Path(p) for p in parents])]

    def run_cleanup(self, path, m, calls, parents=()):
        with contextlib.ExitStack() as stack:
            for item in self.env(calls, parents):
                stack.enter_context(item)
            return wsl_owned.cleanup(path, m)

    def test_checks_before_any_removal(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(fixture, 'FIXTURE_PARENT', Path(tmp)):
            path, m, root = self.owned(tmp)
            elsewhere = Path(tmp) / 'elsewhere'
            elsewhere.mkdir(mode=0o700)
            (elsewhere / fixture.MARKER).write_text(json.dumps({'token': TOKEN, 'sourceSha': C_SHA}))
            tampered = [('marker', lambda: (root / fixture.MARKER).write_text('{}'), m),
                        ('passed copy', lambda: None, dict(m, fixtureRoot=str(elsewhere))),
                        ('disk root', lambda: common.dump(path, dict(m, fixtureRoot=str(elsewhere))), dict(m, fixtureRoot=str(elsewhere))),
                        ('mode', lambda: root.chmod(0o755), m)]
            for name, damage, given in tampered:
                common.dump(path, m)
                (root / fixture.MARKER).write_text(json.dumps({'token': TOKEN, 'sourceSha': C_SHA}))
                root.chmod(0o700)
                damage()
                calls = []
                with self.assertRaises(ValueError, msg=name):
                    self.run_cleanup(path, given, calls)
                self.assertEqual(calls, [], name)  # refused before any process or removal
                self.assertTrue((root / 'P-CL').is_dir() and elsewhere.is_dir(), name)

    def test_parents_removed_only_when_empty_and_recorded(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(fixture, 'FIXTURE_PARENT', Path(tmp)):
            a, ab, c = Path(tmp) / 'p' / 'a', Path(tmp) / 'p' / 'a' / 'b', Path(tmp) / 'p' / 'c'
            path, m, root = self.owned(tmp, absentParentsBefore=[str(ab), str(a), str(c)])
            ab.mkdir(parents=True)
            c.mkdir()
            (c / 'keep').write_text('not ours')
            calls = []
            with self.assertRaisesRegex(ValueError, 'parent'):  # recorded, but not a parent the product creates
                self.run_cleanup(path, m, calls, parents=[ab, a])
            self.assertEqual(calls, [])
            self.assertTrue(ab.is_dir() and root.is_dir())
            result = self.run_cleanup(path, m, calls, parents=[ab, a, c])
            self.assertEqual(result['status'], 'PASS')
            self.assertFalse(ab.exists() or a.exists() or root.exists())
            self.assertTrue((c / 'keep').is_file())
            rows = json.loads((path.parent / 'fixture-cleanup.json').read_text())['parents']
            self.assertEqual({r['path']: r['state'] for r in rows}, {str(ab): 'removed', str(a): 'removed', str(c): 'retained'})


class FixMinor(unittest.TestCase):
    """M1, M7, M10, M13, M14."""

    def test_sampler_counts_its_passes(self):
        with tempfile.TemporaryDirectory() as tmp:
            proc = Path(tmp)
            (proc / '20').mkdir()
            (proc / '20' / 'stat').write_text('20 (bash) S 10 0 0\n')
            (proc / '20' / 'cmdline').write_bytes(b'bash\0-ic\0true\0')
            sampler = wsl_daemon.Sampler(interval=0.01, proc=proc)
            sampler.watch(10)
            deadline = time.monotonic() + 5
            while not sampler.rows and time.monotonic() < deadline:
                time.sleep(0.01)
            result = sampler.result()
            self.assertGreaterEqual(result['loops'], 1)
            self.assertEqual([r['flag'] for r in result['flagged']], ['bash -ic'])
            loops = result['loops']
            time.sleep(0.05)
            self.assertEqual(sampler.result()['loops'], loops)  # stopped and joined

    def test_cs4_needs_a_sampler_pass(self):
        tools = {'checks': [{'id': 'tool.' + t} for t in ('claude', 'codex', 'opencode', 'pi')]}
        for loops, with_agy, status in ((0, False, 'NOT_RUN'), (3, False, 'FAIL'), (3, True, 'PASS')):
            if with_agy:
                tools['checks'].append({'id': 'tool.agy'})
            with tempfile.TemporaryDirectory() as tmp:
                rows = daemon_rows.DaemonRows(lambda method, params: tools, lambda: {}, lambda *a, **k: None, tmp, 'wsl-fresh')
                with patch.object(daemon_rows, 'require_lock', NO_LOCK):
                    rows.cs4(sampled={'descendants': {'samples': 0, 'loops': loops, 'flagged': [], 'argv0': []}})
                row = json.loads((Path(tmp) / 'cases' / 'CS4.json').read_text())
                self.assertEqual(row['status'], status, loops)
                self.assertNotIn('samples', json.dumps(row['parts']))

    def test_install_setup_and_mcp_evidence_is_redacted(self):
        with tempfile.TemporaryDirectory() as tmp:
            data = Path(tmp) / 'devbox-linux'
            data.write_bytes(b'bin')
            m = {'linuxArtifacts': {'candidate': {'path': str(data), 'sha256': hashlib.sha256(b'bin').hexdigest()}}, 'acceptBinary': '/x'}
            secret = b'export GH_TOKEN=ghp_abcdef\nmail jihoon@example.com\nfailed\n'
            run = lambda argv, **kw: subprocess.CompletedProcess(argv, 70, b'', secret)
            with patch.object(wsl_daemon, 'require_lock', NO_LOCK), self.assertRaises(common.CommandFailed) as caught:
                wsl_daemon.install_binary(m, 'candidate', {'install': 'I', 'sha256': {'install': 'h'}}, run=run, home=Path(tmp))
            self.assertNotIn('ghp_abcdef', caught.exception.stderr + str(caught.exception))
            self.assertNotIn('jihoon@example.com', caught.exception.stderr)
            self.assertIn('failed', caught.exception.stderr)
        report = json.dumps({'steps': [{'id': 'env', 'ok': True, 'message': ''}]}).encode()
        run = lambda argv, **kw: subprocess.CompletedProcess(argv, 0, report, b'password: hunter2\nUtilAcceptVsock:273: accept4 failed 110\n')
        with patch.object(wsl_daemon, 'require_lock', NO_LOCK), patch.object(wsl_daemon, 'env_summary', lambda m: {'present': False}):
            row = wsl_daemon.setup({}, 'candidate', 'launch', {'exec': 'E'}, run=run)
        self.assertNotIn('hunter2', row['stderr'])
        self.assertIn('UtilAcceptVsock:273: accept4 failed 110', row['stderr'])  # attribution still counts it
        client = mcp_stdio.McpClient(lambda: {}, '/h', lambda row: None)
        reply = {'jsonrpc': '2.0', 'id': 2, 'result': {'content': [{'type': 'text', 'text': json.dumps(
            {'items': [{'id': 'a1', 'tokens': {'input': 5}, 'note': 'me@example.com', 'key': 'sk-abcdefgh12'}]})}]}}
        client._keep(json.dumps({'jsonrpc': '2.0', 'id': 2, 'method': 'tools/call'}), json.dumps(reply))
        kept = '\n'.join(client.pairs[-1]['response'])
        for secret in ('me@example.com', 'sk-abcdefgh12'):
            self.assertNotIn(secret, kept)
        self.assertIn('"input": 5', kept)  # one line per value: only the matching lines are blanked
        self.assertIn('"id": "a1"', kept)

    def test_mcp_start_failure_is_not_run(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        (Path(tmp.name) / 'cases').mkdir()
        results = []

        def no_server(baseline=False):
            raise RuntimeError('MCP reply deadline: initialize')
        stub = Fake(cases=['H1', 'H1X-SHELL'], evidence=Path(tmp.name), pending=lambda case: True, journal_since=lambda t0: [],
                    case_result=lambda *a, **k: results.append(a), mcp=no_server, closed_mcp=[])
        stub.with_mcp = lambda function, baseline=False: driver.Session.with_mcp(stub, function, baseline)
        driver.Session.guarded(stub, ['H1', 'H1X-SHELL'], lambda _selected: stub.with_mcp(lambda client: self.fail('block ran')))
        self.assertEqual([(r[0], r[1]) for r in results], [('H1', 'NOT_RUN'), ('H1X-SHELL', 'NOT_RUN')])
        self.assertTrue(all('MCP' in r[3] for r in results))
        self.assertEqual(len(stub.closed_mcp), 1)

    def test_bytecode_refusal_and_child_python(self):
        with tempfile.TemporaryDirectory() as tmp:
            driver.refuse_bytecode(tmp)
            (Path(tmp) / '__pycache__').mkdir()
            with self.assertRaises(SystemExit):
                driver.refuse_bytecode(tmp)
        source = (BASE / 'driver.py').read_text()
        self.assertLess(source.index('refuse_bytecode(Path(__file__)'), source.index('from common import'))  # before any helper import
        self.assertIn('sys.dont_write_bytecode = True', source[:source.index('from common import')])
        source = '\n'.join((BASE / file).read_text() for file in validate.DRIVER_MODULES)
        children = re.findall(r"\['python3'[^\]]*", source)
        self.assertEqual(len(children), 2)  # validate.py, and g1/g2
        self.assertTrue(all(c.startswith("['python3', '-B',") for c in children), children)

    def test_setup_timeout_under_broken_interop(self):
        def run(argv, **kw):
            raise subprocess.TimeoutExpired(argv, 90, stderr=b'stuck in the login shell\n')
        with patch.object(wsl_daemon, 'require_lock', NO_LOCK), self.assertRaises(wsl_daemon.StepFailed) as caught:
            wsl_daemon.setup({}, 'candidate', 'launch', {'exec': 'E'}, run=run)
        failure = caught.exception.failure
        self.assertEqual((failure['shellInit'], failure['timeout']), ('setup-timeout', True))
        broken = matrix(interopBroken=True)
        evidence.record(broken, 'C1', 'FAIL', [], 'Step failed', failure=failure)
        self.assertEqual((broken['cases']['C1']['status'], broken['cases']['C1']['reason']), ('NOT_RUN', evidence.reason('R-IOP-STALL')))
        working = matrix(interopBroken=False)
        evidence.record(working, 'C1', 'FAIL', [], 'Step failed', failure=failure)
        self.assertEqual(working['cases']['C1']['status'], 'FAIL')


class FixConsoleWatch(unittest.TestCase):
    """I3: W1-F (a) from one long-lived watcher; any new console window fails (a); the achieved interval is recorded and
    (a) is not proven (NOT_RUN) when it exceeds the matrix bound (W1 (바): every 500 ms)."""
    TERMINAL = (11, 100, 'WindowsTerminal')

    def watched(self, lines, alive=True):
        return w1_windows.ConsoleWatch(FakeWatch(lines, alive)).result()

    def test_cadence_and_new_windows(self):
        steady = [sample(i, i * 250.0, self.TERMINAL) for i in range(8)]
        result = self.watched(steady)
        self.assertEqual((result['part'], result['samples'], result['achievedIntervalMs'], result['boundMs']), (True, 8, 250.0, 500))
        slow = steady[:4] + [sample(4, 1450.0, self.TERMINAL)] + [sample(i, 1450.0 + (i - 4) * 250, self.TERMINAL) for i in range(5, 8)]
        result = self.watched(slow)
        self.assertEqual((result['part'], result['achievedIntervalMs'], result['overBound']), (None, 700.0, 1))  # fail closed: not proven
        self.assertIsNone(self.watched(steady[:3] + steady[4:])['part'])  # a skipped sample
        self.assertIsNone(self.watched(steady[:1])['part'])  # fewer than two samples
        self.assertIsNone(self.watched(steady, alive=False)['part'])  # the watcher ended before the run did
        self.assertIsNone(self.watched(steady + ['{"i": 8, "ms": 20'])['part'])  # a cut line
        flash = steady[:3] + [sample(3, 750.0, self.TERMINAL, (42, 4321, 'cmd'))] + steady[4:]
        result = self.watched(flash)
        self.assertIs(result['part'], False)  # a short flash of any new console window fails (a)
        self.assertEqual(result['newWindows'], [{'hwnd': 42, 'pid': 4321, 'class': 'ConsoleWindowClass', 'name': 'cmd', 'firstMs': 750.0}])
        self.assertIs(self.watched(flash[:3] + [sample(3, 1400.0, self.TERMINAL, (42, 4321, 'cmd'))])['part'], False)  # also over the bound

    def test_one_watcher_for_the_run(self):
        started = []
        win = Fake(console_watch=lambda nonce, seconds: started.append((nonce, seconds)) or FakeWatch([sample(0, 0.0)]))
        w1 = w1_windows.W1(None, lambda: {'windowsRoot': 'C:\\dev\\devbox-s7-accept-240f00aa-1234abcd'}, None, tempfile.mkdtemp(), win, answers(),
                           'marker', None)
        self.addCleanup(shutil.rmtree, str(w1.evidence))
        w1.start_consoles()
        self.assertEqual(started, [('240f00aa-1234abcd', w1_windows.WATCH['seconds'])])
        self.assertIsNotNone(w1.consoles)
        dead = FakeWatch([], first=False)
        w1.win = Fake(console_watch=lambda nonce, seconds: dead)
        w1.start_consoles()
        self.assertIsNone(w1.consoles)
        self.assertIn('TimeoutError', w1.console_error)
        self.assertEqual(dead.closed, 1)  # a watcher that never sampled is closed at once

    def test_watch_action_is_bounded_and_read_only(self):
        text = (BASE / 'native-observe.ps1').read_text()
        self.assertIn("'console-watch'", text.split('\n', 2)[1])  # in the ValidateSet
        block = text[text.index("if ($Action -eq 'console-watch')"):]
        block = block[:block.index('\n}\n')]
        for needed in ('$WatchSeconds -gt 3600', '$IntervalMs -gt 500', 'Add-Type -TypeDefinition $consoleType', '[Diagnostics.Stopwatch]::StartNew()',
                       '[Console]::Out.Flush()', 'OpenStandardInput', 'IsCompleted'):
            self.assertIn(needed, block)
        self.assertEqual(text.count('Add-Type -TypeDefinition $consoleType'), 2)  # one type, used by both console actions


class FixR2StopMatches(unittest.TestCase):
    """Round 2 item 1: a stop keeps the pattern name, every captured line that matched (at most 5, each with 2 lines of
    context above and below) and the last 15 lines, all through redact() and bounded. The patterns are unchanged."""

    def stopped(self, lines, tool='opencode'):
        pane, _ = screen_pane(lines)
        with self.assertRaises(agents_live.StopPrompt) as caught:
            pane.capture('t1', tool)
        return caught.exception

    def test_a_match_above_the_last_15_lines_is_kept(self):
        lines = ['row %d' % i for i in range(60)]
        lines[9], lines[10] = 'token: abc', '  Paste your API key below'  # run 2: opencode matched above the last 15 lines
        error = self.stopped(lines)
        self.assertEqual(error.pattern, 'api-key')
        self.assertEqual(error.screen, agents_live.redact(lines[-15:]))  # as before
        self.assertEqual(error.match_count, 1)
        self.assertEqual(error.matches, [{'index': 10, 'line': '  Paste your API key below',
                                          'context': ['row 8', '[redacted]', '  Paste your API key below', 'row 11', 'row 12']}])

    def test_at_most_five_clamped_and_bounded(self):
        lines = ['Enter your API key %d' % i for i in range(7)] + ['x'] * 10 + ['api key ' + 'y' * 5000]
        error = self.stopped(lines)
        self.assertEqual((error.match_count, [m['index'] for m in error.matches]), (8, [0, 1, 2, 3, 4]))
        self.assertEqual(error.matches[0]['context'], lines[0:3])  # clamped at the top edge
        last = self.stopped(['x'] * 3 + [lines[-1]]).matches[0]
        self.assertEqual(len(last['context']), 3)  # clamped at the bottom edge
        self.assertLessEqual(max(len(line) for line in last['context']), agents_live.STOP_WIDTH)
        self.assertLessEqual(max(len(line) for line in self.stopped([lines[-1]]).screen), agents_live.STOP_WIDTH)

    def test_the_block_and_the_driver_keep_the_matches(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        tmux, clock = FakeTmux(), FakeClock()
        m = {'nonce': NONCE, 'terminalIds': ['t1'], 'agents': {}}
        pane = agents_live.Pane(lambda: m, answers(), NONCE, run=tmux, clock=clock)
        live = agents_live.Live(lambda method, params: {}, lambda: m, lambda *a, **k: None, Path(tmp.name), answers(), NONCE, pane, None,
                                clock=clock, home=tmp.name)
        tmux.screen = 'opencode 1.19\n Your API key is missing \n> '
        with patch.object(agent_observations, 'require_lock', NO_LOCK):
            agents_live.run_block(live, 'opencode', {'H3'}, [('H3', lambda live, tasks: live.capture('H3', 't1', 'opencode'))])
        stop = json.loads((Path(tmp.name) / 'cases' / 'H3.json').read_text())['stop']
        self.assertEqual((stop['pattern'], stop['matchCount'], stop['matches'][0]['index']), ('api-key', 1, 1))
        self.assertEqual(stop['lines'], agents_live.redact(['opencode 1.19', ' Your API key is missing ', '> ']))
        results = []
        stub = Fake(cases=['H3'], evidence=Path(tmp.name), pending=lambda case: True, journal_since=lambda t0: [],
                    case_result=lambda *a, **k: results.append(a))

        def stop_here(_selected):
            raise agents_live.StopPrompt('Unexpected tool screen (api-key)', 'api-key', ['l'], [{'index': 0, 'line': 'l', 'context': ['l']}], 1)
        driver.Session.guarded(stub, ['H3'], stop_here)
        written = json.loads((Path(tmp.name) / 'cases' / 'H3-stop.json').read_text())
        self.assertEqual(written, {'pattern': 'api-key', 'lines': ['l'], 'matches': [{'index': 0, 'line': 'l', 'context': ['l']}], 'matchCount': 1})

    def test_patterns_unchanged(self):
        self.assertEqual([(name, p.pattern) for name, p in agents_live.STOP_PATTERNS],
                         [('update', '(?i)update available|new version|update now'), ('login', '/login|(?i:\\bsign in\\b|\\blog in\\b)'),
                          ('terms', '(?i)terms of (?:service|use)|privacy policy|accept (?:the )?terms'),
                          ('onboarding', '(?i)choose the text style|select login method|onboarding'), ('api-key', '(?i)\\bapi key\\b')])


class FixR2PiBanner(unittest.TestCase):
    """Round 2 item 2 (Ruling 83): pi's passive update banner, exactly its three lines, is the one allowed notice, for pi
    only, recorded as `passiveNotices`. Any other update text stops, for every tool, and so does the banner when another
    line also matches."""

    def test_run2_pi_capture_is_not_a_stop(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        m = {'nonce': NONCE, 'terminalIds': ['t1'], 'agents': {}}
        pane, _ = screen_pane(RUN2_PI, m)
        live = agents_live.Live(lambda method, params: {}, lambda: m, lambda *a, **k: None, Path(tmp.name), answers(), NONCE, pane, None,
                                clock=FakeClock(), home=tmp.name)
        pane.begin('K1X-SEND')
        self.assertEqual(live.capture('K1X-SEND', 't1', 'pi'), RUN2_PI[:-1])
        live.capture('K1X-SEND', 't1', 'pi')
        self.assertIsNone(pane.stopped)
        live.finish('K1X-SEND', 'PASS')
        row = json.loads((Path(tmp.name) / 'cases' / 'K1X-SEND.json').read_text())
        self.assertEqual(row['passiveNotices'], [{'lines': agents_live.redact(RUN2_PI[2:5]), 'seen': 2}])

    def test_boxed_or_twice_is_still_the_banner(self):
        boxed = ['│ Update Available                         │', '│  New version 12.40.3 is available. Run pi update │',
                 '┃ Changelog: https://pi.dev/changelog ┃', '│ ⠹ Working │']
        pane, _ = screen_pane(boxed + ['x'] + RUN2_PI)
        pane.begin('H4')
        pane.capture('t1', 'pi')
        self.assertEqual(len(pane.notices), 2)

    def test_everything_else_still_stops(self):
        cases = [(RUN2_PI + ['Update now? (y/n)'], 'pi', 'update'), (RUN2_PI, 'codex', 'update'), (RUN2_PI, 'opencode', 'update'),
                 (['codex 0.166', '  ✨ Update available! 0.166.0 -> 0.170.0', '  Run npm i -g @openai/codex to update'], 'codex', 'update'),
                 (['  ✨ Update available! 0.166.0 -> 0.170.0'], 'pi', 'update'),
                 ([line.replace('1.4.0', '1.4') for line in RUN2_PI], 'pi', 'update'),
                 ([line.replace('1.4.0', 'v1.4.0') for line in RUN2_PI], 'pi', 'update'),
                 (RUN2_PI[:4] + ['x'] + RUN2_PI[4:], 'pi', 'update'),  # not three lines in a row
                 ([line.replace('Update Available', 'Update Available - press u to update now') for line in RUN2_PI], 'pi', 'update'),
                 (RUN2_PI + ['  /login to continue'], 'pi', 'login')]  # the other patterns are still checked after the exemption
        for lines, tool, pattern in cases:
            pane, _ = screen_pane(lines)
            with self.assertRaises(agents_live.StopPrompt, msg=(tool, lines[-1])) as caught:
                pane.capture('t1', tool)
            self.assertEqual(caught.exception.pattern, pattern, (tool, lines[-1]))
        pane, _ = screen_pane(RUN2_PI + ['Update now? (y/n)'])
        with self.assertRaises(agents_live.StopPrompt) as caught:
            pane.capture('t1', 'pi')
        self.assertEqual([m['index'] for m in caught.exception.matches], [2, 3, 15])  # the banner lines count when it stops

    def test_readme_names_the_one_allowed_notice(self):
        text = harness_readme()
        self.assertIn('an allowed notice', text)
        self.assertIn('New version <x.y.z> is available. Run pi update', text)
