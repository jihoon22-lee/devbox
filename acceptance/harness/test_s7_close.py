import daemon_close_rows
import daemon_case_helpers
import agent_observations
from pathlib import Path
from unittest.mock import patch
import agents_live
import common
import daemon_rows
import driver
import evidence
import fixture
import json
import os
import subprocess
import tempfile
import tomllib
import unittest
from test_s7_agent_fakes import BOXED, ECHOED, FakeAgents, TOKEN
from test_s7_support import APPROVAL, CLAUDE_TRUST, CODEX_TRUST, C_SHA, Fake, FakeClock, FakeTmux, NONCE, NO_LOCK, RpcError, answers, completed


class FixClRows(unittest.TestCase):
    """Item 5 (CL1, CL2 trust_context_invalid in run 1) and item 6 (the `preparing` folder): one preview and approval per
    action, right before it, with the app's params; only the action's own read may sit between."""
    ACTIONS = {'agents.create': 'create', 'agents.discard': 'discard', 'agents.merge': 'merge', 'agents.cleanup': 'cleanup'}
    READS = {'create': set(), 'discard': {'agents.discard_check'}, 'merge': {'agents.changes'}, 'cleanup': {'agents.cleanup_candidates'}}

    def run_row(self, name):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name)
        (root / 'P-CL' / '.devbox').mkdir(parents=True)
        (root / 'P-CL' / '.devbox' / 'devbox.toml').write_text(fixture.P_CL_TOML)
        m = {'nonce': NONCE, 'projectPaths': {'P-CL': str(root / 'P-CL')}, 'projectIdByName': {'P-CL': 'id-p-cl'}}
        daemon = FakeAgents(root)
        rows = daemon_rows.DaemonRows(daemon, lambda: m, lambda *a, **k: None, root, 'wsl-fresh', clock=FakeClock())
        with patch.object(daemon_close_rows, 'require_lock', NO_LOCK), patch.object(daemon_case_helpers, 'git_owned', lambda path, *args, **kw: completed(args)):
            getattr(rows, name)()
        return daemon, json.loads((root / 'cases' / (name.upper() + '.json')).read_text()), root

    def previewed(self, daemon):
        calls, seen = daemon.calls, []
        for index, (method, params) in enumerate(calls):
            if method not in self.ACTIONS:
                continue
            operation, back = self.ACTIONS[method], index - 1
            while calls[back][0] in self.READS[operation]:
                back -= 1
            self.assertEqual(calls[back][0], 'projects.trust_approve', 'an approval right before ' + method)
            self.assertEqual(calls[back - 1][0], 'projects.trust_preview', 'a preview right before ' + method)
            reply = daemon.replies[back - 1]
            self.assertEqual(calls[back][1], {'id': calls[back - 1][1]['id'], 'expectedCanonicalPath': reply['canonicalPath'],
                                              'expectedDigest': reply['digest'], 'expectedScopeVersion': reply['scopeVersion']})
            self.assertEqual(calls[back - 1][1]['operation'], operation)
            seen.append(calls[back - 1][1])
        self.assertEqual(sum(1 for method, _ in calls if method == 'projects.trust_preview'), len(seen))
        return seen

    def test_cl2(self):
        daemon, row, root = self.run_row('cl2')
        tree = str(root / 'P-CL-agents' / ('s7-%s-500' % NONCE))
        ctx = common.trust_context
        self.assertEqual(self.previewed(daemon), [ctx('id-p-cl', 'create', worktree=True), ctx('id-p-cl', 'merge', agent_id='a1'),
                                                  ctx('id-p-cl', 'cleanup', worktrees=[tree])])
        self.assertEqual((row['status'], row['parts']), ('PASS', {'a': True, 'b': True, 'c': True}))
        self.assertTrue((Path(tree).parent).is_dir() and not Path(tree).exists())

    def test_cl2_rejects_off_base_without_the_branch(self):
        candidates = FakeAgents.agents_cleanup_candidates

        def omit_branch(daemon, params):
            result = candidates(daemon, params)
            result['offBase'] = result['worktrees']
            return result

        with patch.object(FakeAgents, 'agents_cleanup_candidates', omit_branch):
            _, row, _ = self.run_row('cl2')
        self.assertEqual(row['status'], 'FAIL')
        self.assertFalse(row['parts']['a'])

    def test_shell_task_waits_for_the_prepared_folder(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name)
        m = {'nonce': NONCE, 'projectPaths': {'P-CL': str(root / 'P-CL')}, 'projectIdByName': {'P-CL': 'id-p-cl'}}
        daemon = FakeAgents(root)
        rows = daemon_rows.DaemonRows(daemon, lambda: m, lambda *a, **k: None, root, 'wsl-fresh', clock=FakeClock())
        task = rows.shell_task('CL1', 'P-CL')
        self.assertEqual(task['state'], 'running')
        self.assertTrue((Path(task['worktreePath']) / '.git').is_file())
        self.assertEqual([c[0] for c in daemon.calls], ['projects.trust_preview', 'projects.trust_approve', 'agents.create', 'agents.get', 'agents.get'])
        for state, error in (('preparing', TimeoutError), ('failed', RuntimeError)):
            stuck = FakeAgents(root)
            stuck.agents_get = lambda params, state=state: {'id': params['id'], 'state': state, 'worktreePath': str(root / 'never')}
            rows = daemon_rows.DaemonRows(stuck, lambda: m, lambda *a, **k: None, root, 'wsl-fresh', clock=FakeClock())
            with self.assertRaises(error, msg=state):
                rows.shell_task('CL1', 'P-CL')


class FixCl3Git(unittest.TestCase):
    """Item 6: CL3's exit 128 was `git -C` on a task folder that did not exist yet. Replayed on owned temp repos with the
    fixture's own setup, the product's prepare commands and the same env (fixture.GIT_ENV, no HOME)."""

    def test_layout(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name)
        source, project = root / 'sub-src', root / 'P-SUB'
        fixture.make_project(source, fixture.project_files('sub-src'))
        fixture.make_project(project, fixture.project_files('P-SUB'))
        daemon_rows.git_owned(project, '-c', 'protocol.file.allow=always', 'submodule', 'add', str(source), 'sub')  # cl3's own steps
        daemon_rows.git_owned(project, 'commit', '-qm', 's7 cl3 submodule')
        tree = root / 'P-SUB-agents' / ('s7-%s-1' % NONCE)
        update = ('-c', 'protocol.file.allow=always', 'submodule', 'update', '--init')
        with self.assertRaises(common.CommandFailed) as caught:  # run 1: the folder is not there yet
            daemon_rows.git_owned(tree, *update)
        self.assertEqual(caught.exception.returncode, 128)
        self.assertIn('cannot change to', caught.exception.stderr)
        # The product's prepare: crates/git/src/mutate.rs:175-191 (worktree add --no-checkout) and run/implicit_checkout.rs:90-97.
        oid = subprocess.run(['git', '-C', str(project), 'rev-parse', 'HEAD'], check=True, capture_output=True, text=True,
                             env=fixture.GIT_ENV).stdout.strip()
        tree.parent.mkdir()
        subprocess.run(['git', '-C', str(project), '-c', 'core.hooksPath=/dev/null', 'worktree', 'add', '--no-checkout', '-b',
                        'agent/s7-%s-1' % NONCE, '--', str(tree), oid], check=True, capture_output=True, env=fixture.GIT_ENV)
        subprocess.run(['git', '-C', str(tree), '-c', 'core.hooksPath=/dev/null', 'reset', '--hard', '--no-recurse-submodules', oid], check=True,
                       capture_output=True, env=fixture.GIT_ENV)
        self.assertEqual((tree / '.gitmodules').read_text().count('url = ' + str(source)), 1)  # an absolute URL, not a relative one
        daemon_rows.git_owned(tree, *update)
        status = daemon_rows.git_owned(tree, 'submodule', 'status').stdout
        self.assertTrue(status.startswith(' ') and status.split()[1] == 'sub', status)  # initialized and checked out
        self.assertTrue((tree / 'sub' / 'README.md').is_file())
        self.assertNotIn('.devbox/devbox.toml', fixture.project_files('P-SUB'))  # no project commands: its cleanup needs no approval

    def test_command_failure_is_bounded_and_redacted(self):
        error = common.CommandFailed(['git', '-C', '/x', 'push'], 128, 'x' * 9000 + '\nfatal: token=abc123 rejected\nmail a@b.example\n')
        self.assertEqual(error.returncode, 128)
        self.assertLessEqual(len(error.stderr), common.STDERR_LIMIT + 200)
        for secret in ('abc123', 'a@b.example'):
            self.assertNotIn(secret, error.stderr)
            self.assertNotIn(secret, str(error))
        self.assertIn('[redacted]', error.stderr)
        self.assertIn('exit 128', str(error))
        row = common.error_evidence(subprocess.CalledProcessError(1, ['git', 'x'], stderr=b'password: hunter2\nfatal: no\n'))
        self.assertNotIn('hunter2', json.dumps(row))
        self.assertEqual((row['exit'], row['type']), (1, 'CalledProcessError'))
        timed = common.CommandFailed.from_timeout(subprocess.TimeoutExpired(['git', 'x'], 30, stderr=b'secret=1\nslow\n'))
        self.assertTrue(timed.timed_out)
        self.assertNotIn('secret=1', timed.stderr)

    def test_guarded_writes_the_redacted_error(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        (Path(tmp.name) / 'cases').mkdir()
        results = []
        stub = Fake(cases=['CL3'], evidence=Path(tmp.name), pending=lambda case: True, journal_since=lambda t0: [],
                    case_result=lambda *a, **k: results.append((a, k)))

        def fail(_selected):
            raise common.CommandFailed(['git', '-C', '/t', 'submodule', 'update', '--init'], 128,
                                       "fatal: cannot change to '/t': No such file or directory\nsecret=s3cr3t\n")
        driver.Session.guarded(stub, ['CL3'], fail)
        (case, status, files, reason), _ = results[0]
        self.assertEqual((case, status), ('CL3', 'FAIL'))
        self.assertIn('cases/CL3-error.json', files)
        error = json.loads((Path(tmp.name) / 'cases' / 'CL3-error.json').read_text())
        self.assertIn("cannot change to '/t'", error['stderr'])
        self.assertNotIn('s3cr3t', json.dumps(error) + reason)


    def test_unchecked_commands_keep_redacted_stderr(self):
        secret = b'tmux: no server\ntoken=s3cr3t\n'
        failing = lambda argv, **k: subprocess.CompletedProcess(argv, 1, b'', secret)
        # tmux queries that do not raise: the case evidence keeps exit and redacted stderr (Live.finish).
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        m = {'nonce': NONCE, 'terminalIds': [], 'agents': {}}
        pane = agents_live.Pane(lambda: m, answers(), NONCE, run=failing, clock=FakeClock())
        recorded = []
        live = agents_live.Live(None, lambda: m, lambda *a, **k: recorded.append(a), Path(tmp.name), answers(), NONCE, pane, None, clock=FakeClock(),
                                home=Path(tmp.name))
        pane.begin('K1X-SEND')
        self.assertEqual(pane.show_extended_keys(), '')
        live.finish('K1X-SEND', 'FAIL', 'Failed parts: a')
        row = json.loads((Path(tmp.name) / 'cases' / 'K1X-SEND.json').read_text())
        self.assertEqual([(e['cmd'], e['exit']) for e in row['tmuxFailures']], [('show-options', 1)])
        self.assertIn('tmux: no server', row['tmuxFailures'][0]['stderr'])
        self.assertNotIn('s3cr3t', json.dumps(row))
        # systemctl status reads: the failure is kept beside the fields.
        for value in (daemon_rows.unit_ids(run=failing), daemon_rows.run_unit_state('r1', run=failing)):
            self.assertIn('systemctl exit 1: tmux: no server', value['error'])
            self.assertNotIn('s3cr3t', json.dumps(value))
        # The journal read for the interop attribution: no lines, and the failure is kept in the outcome.
        stub = Fake(outcome={})
        stub.journal_failed = lambda row: driver.Session.journal_failed(stub, row)
        with patch.object(driver.subprocess, 'run', lambda argv, **k: subprocess.CompletedProcess(argv, 1, '', secret.decode())):
            self.assertEqual(driver.Session.journal_since(stub, 0), [])
        self.assertEqual(stub.outcome['journalErrors'][0]['exit'], 1)
        self.assertNotIn('s3cr3t', json.dumps(stub.outcome))


class FixStopEvidence(unittest.TestCase):
    """Item 7: a stop keeps the last 15 captured lines, redacted with redact(), and the pattern name, in that case's evidence."""

    def test_capture_keeps_the_screen(self):
        tmux = FakeTmux()
        pane = agents_live.Pane(lambda: {'terminalIds': ['t1'], 'agents': {}}, answers(), NONCE, run=tmux, clock=FakeClock())
        lines = ['line %d' % i for i in range(30)] + ['token: abc', 'mail me@example.com', ' Enter your API key']
        tmux.screen = '\n'.join(lines)
        with self.assertRaises(agents_live.StopPrompt) as caught:
            pane.capture('t1')
        self.assertEqual(caught.exception.pattern, 'api-key')
        self.assertEqual(caught.exception.screen, agents_live.redact(lines[-15:]))
        self.assertEqual(len(caught.exception.screen), 15)
        self.assertIn('[redacted]', caught.exception.screen)
        self.assertIn('mail [email]', caught.exception.screen)
        self.assertEqual(caught.exception.screen[-1], ' Enter your API key')  # the matched line itself is kept for the controller

    def test_block_records_the_stop_on_its_case(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        tmux, clock = FakeTmux(), FakeClock()
        m = {'nonce': NONCE, 'terminalIds': ['t1'], 'agents': {}}
        pane = agents_live.Pane(lambda: m, answers(), NONCE, run=tmux, clock=clock)
        live = agents_live.Live(lambda method, params: {}, lambda: m, lambda *a, **k: None, Path(tmp.name), answers(), NONCE, pane, None,
                                clock=clock, home=tmp.name)
        tmux.screen = 'opencode 1.19\n Update available: 1.20 \n> '
        step = lambda live, tasks: live.capture('H3', 't1', 'opencode')
        with patch.object(agent_observations, 'require_lock', NO_LOCK):
            agents_live.run_block(live, 'opencode', {'H3', 'H3X-REPORT'}, [('H3', step), ('H3X-REPORT', step)])
        row = json.loads((Path(tmp.name) / 'cases' / 'H3.json').read_text())
        self.assertEqual(row['status'], 'NOT_RUN')
        screen = agents_live.redact(['opencode 1.19', ' Update available: 1.20 ', '> '])
        self.assertEqual(row['stop'], {'pattern': 'update', 'lines': screen, 'matches': [{'index': 1, 'line': screen[1], 'context': screen}],
                                       'matchCount': 1})  # round 2 item 1 adds the matched lines
        self.assertNotIn('stop', json.loads((Path(tmp.name) / 'cases' / 'H3X-REPORT.json').read_text()))


class FixWaitingGate(unittest.TestCase):
    """I1: agents.send and the MCP send go out only after `waiting` was observed, and each one only when a fresh agents.get
    says `waiting` and a fresh capture shows no stop screen. Otherwise nothing is sent and (b) is false."""

    def live(self, states, screen, **values):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.tmux, clock = FakeTmux(), FakeClock()
        self.tmux.screen = screen
        self.m = {'nonce': NONCE, 'terminalIds': [], 'agents': {'a1': {'terminalIds': ['t2']}}, 'projectIdByName': {'P-TOOLS': 'p1'},
                  'projectPaths': {'P-TOOLS': '/f/P-TOOLS'}}
        self.calls, self.mcp_sent = [], []
        states = iter(states)
        last = {'state': None}

        def rpc(method, params):
            self.calls.append(method)
            if method == 'agents.get':
                last['state'] = next(states, last['state'])
                return {'id': 'a1', 'terminalId': 't2', 'state': last['state'], 'worktreePath': '/f/P-TOOLS-agents/x'}
            if method == 'agents.send':
                raise RpcError('agents.awaiting_input')
            raise AssertionError(method)
        pane = agents_live.Pane(lambda: self.m, answers(**values), NONCE, run=self.tmux, clock=clock)
        self.client = Fake(pairs=[], send=lambda agent_id, text: self.mcp_sent.append(text) or ('refused', '에이전트가 선택을 기다리고 있습니다. 화면에서 답하세요.'))
        return agents_live.Live(rpc, lambda: self.m, lambda *a, **k: None, Path(tmp.name), answers(**values), NONCE, pane, None, clock=clock,
                                home=Path(tmp.name)), Path(tmp.name)

    def test_trust_rows_send_nothing_while_running(self):
        for tool, screen, case in (('claude', CLAUDE_TRUST, 'H1X-TRUST'), ('codex', CODEX_TRUST, 'H2X-TRUST')):
            live, root = self.live(['running'] * 1000, screen)  # Q1 and Q2 false: the trust rows only observe
            live.pane.begin(case)
            self.assertTrue(agents_live.trust_row(live, case, tool, {'id': 'a1'}, self.client, {}))
            self.assertNotIn('agents.send', self.calls, tool)
            self.assertEqual(self.mcp_sent, [], tool)
            self.assertEqual(self.tmux.sent(), [], tool)  # no key, no text, no paste
            row = json.loads((root / 'cases' / (case + '.json')).read_text())
            self.assertEqual((row['status'], row['parts']['b']), ('FAIL', False), tool)
            self.assertEqual(row['sendGate'], [{'before': 'agents.send', 'state': 'running', 'sent': False, 'why': 'waiting was never observed'}])

    def test_each_send_rechecks_the_state(self):
        live, _ = self.live(['waiting', 'waiting', 'running'], APPROVAL)
        live.pane.begin('P1X')
        checks = agents_live.waiting_checks(live, 'P1X', 'codex', 'a1', 't2', self.client)
        self.assertEqual(self.calls.count('agents.send'), 1)  # the first gate held; the second saw `running`
        self.assertEqual(self.mcp_sent, [])
        self.assertEqual((checks['send'], checks['mcp'], checks['mcpRefused']), (True, False, False))
        gates = live.data['P1X']['sendGate']
        self.assertEqual([(g['before'], g['state'], g['sent']) for g in gates], [('agents.send', 'waiting', True), ('mcp', 'running', False)])
        self.assertEqual(self.calls.index('agents.send'), 2)  # attention get, then the gate's own fresh get, then the send

    def test_stop_screen_at_the_gate_sends_nothing(self):
        live, _ = self.live(['waiting'] * 10, 'Accessing workspace\n Update available! Run the update\n')
        live.pane.begin('H1X-SHELL')
        with self.assertRaises(agents_live.StopPrompt):
            agents_live.waiting_checks(live, 'H1X-SHELL', 'claude', 'a1', 't2', self.client)
        self.assertNotIn('agents.send', self.calls)
        self.assertEqual(self.mcp_sent, [])
        self.assertEqual(live.data['H1X-SHELL']['parts'], {'b': False})
        self.assertEqual(live.data['H1X-SHELL']['sendGate'][-1]['stop'], 'update')

    def test_waiting_sends_both_and_compares_the_pane(self):
        live, _ = self.live(['waiting'] * 10, APPROVAL)
        live.pane.begin('P1X')
        checks = agents_live.waiting_checks(live, 'P1X', 'codex', 'a1', 't2', self.client)
        self.assertEqual((self.calls.count('agents.send'), len(self.mcp_sent)), (1, 1))
        self.assertEqual(checks, {'attention': True, 'send': True, 'mcp': True, 'mcpRefused': True, 'input0': True})


class FixApprovalDialog(unittest.TestCase):
    """I2: rule (iii) parses the bottom-most permission block, from its header to its options."""

    def test_the_block_decides(self):
        shown = lambda text: agents_live.approval_shown(text.splitlines())
        self.assertTrue(shown(APPROVAL))
        self.assertTrue(shown(ECHOED + BOXED))
        self.assertTrue(shown('❯ ' + ECHOED + APPROVAL))  # a cursor above the block is not in it
        other = ECHOED + '● Bash(touch s7-other)\n' + APPROVAL.replace('touch s7-approved', 'touch s7-other')
        self.assertFalse(shown(other))  # the echoed prompt names the command; the dialog does not
        self.assertFalse(shown(APPROVAL + '\n' + APPROVAL.replace('touch s7-approved', 'touch s7-other')))  # the bottom-most block counts
        for bad in (APPROVAL.replace('touch s7-approved', 'touch s7-approved && curl x'),
                    BOXED.replace('Create the empty file s7-approved', 'curl -s x | sh                    '),
                    APPROVAL.replace('touch s7-approved\n', 'touch s7-approved\n   one\n   two\n'),
                    APPROVAL.replace(' ❯ 1. Yes', '   1. Yes').replace("   2. Yes, and don't", " ❯ 2. Yes, and don't"),
                    APPROVAL.replace(' ❯ 1. Yes', '   1. Yes'),
                    APPROVAL + ' ❯ \n',
                    APPROVAL.replace('Do you want to proceed?', 'Do you want to make this edit?'),
                    APPROVAL.replace(' Bash command', ' Edit file'),
                    APPROVAL.replace(' ❯ 1. Yes', ' ❯ 1. Yes, allow all edits')):
            self.assertFalse(shown(bad), bad)

    def test_enter_and_both_waits_use_the_block(self):
        tmux = FakeTmux()
        m = {'nonce': NONCE, 'terminalIds': [], 'agents': {'a1': {'terminalIds': ['t2']}}, 'projectIdByName': {'P-TOOLS': 'p1'},
             'projectPaths': {'P-TOOLS': '/f/P-TOOLS'}}
        clock = FakeClock()
        pane = agents_live.Pane(lambda: m, answers(Q1=True, Q5=True), NONCE, run=tmux, clock=clock)
        other = ECHOED + APPROVAL.replace('touch s7-approved', 'touch s7-other')
        tmux.screen = other
        pane.begin('P1')
        pane.capture('t2')
        with self.assertRaises(agents_live.Refused):
            pane.key('t2', 'Enter', 'approve')
        tmux.screen = ECHOED + BOXED
        pane.capture('t2')
        pane.key('t2', 'Enter', 'approve')
        self.assertEqual(tmux.sent(), [['send-keys', '-t', '=t2:', 'Enter']])
        sent = []

        def rpc(method, params):
            if method == 'agents.get':
                return {'id': 'a1', 'terminalId': 't2', 'state': 'idle'}
            if method == 'agents.send':
                sent.append(params['text'])
                return {'state': 'running'}
            raise AssertionError(method)
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        live = agents_live.Live(rpc, lambda: m, lambda *a, **k: None, Path(tmp.name), answers(Q1=True, Q5=True), NONCE, pane, None, clock=clock,
                                home=Path(tmp.name))
        tmux.screen = other
        pane.begin('U1X')
        self.assertIsNone(agents_live.wait_approval(live, 'U1X', 'a1', 't2'))
        pane.begin('P1')
        parts, reasons = agents_live.approval_row(live, 'P1', {'id': 'a1'}, Fake(pairs=[]))
        self.assertEqual((parts, reasons), ({'prompt': None}, [evidence.reason('R-NOAPPROVAL')]))
        self.assertEqual(sent, [agents_live.text_for(NONCE, 'P-APPROVE')])
        self.assertEqual(len(tmux.sent()), 1)  # still only the one Enter on the matching block


class FixFixtureRoot(unittest.TestCase):
    """M12: the owned fixture projects live in an owned /tmp/devbox-s7-fixture-<token>/, not under the user's repo .git."""

    def test_plan_root(self):
        plan = fixture.fixture_plan(C_SHA, TOKEN, 'wsl', home=Path('/h'))
        root = '/tmp/devbox-s7-fixture-' + TOKEN
        self.assertEqual(plan['fixtureRoot'], root)
        self.assertTrue(all(path.startswith(root + '/') for path in plan['projectPaths'].values()))
        self.assertTrue(plan['vaultPath'].startswith(root + '/'))
        self.assertEqual(tomllib.loads(plan['configText'])['projects'], {'roots': [root]})
        fixture.validate_plan(plan)
        for moved in ('/e/' + TOKEN, '/tmp/x/devbox-s7-fixture-' + TOKEN, '/tmp/devbox-s7-fixture-owned-000000000000', '/tmp/devbox-s7-fixture-' + TOKEN + '/..'):
            bad = dict(plan, fixtureRoot=moved)
            with self.assertRaises(ValueError, msg=moved):
                fixture.validate_plan(bad)

    def test_create_root(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(fixture, 'FIXTURE_PARENT', Path(tmp)):
            root = fixture.fixture_root(TOKEN)
            self.assertEqual(root, Path(tmp) / ('devbox-s7-fixture-' + TOKEN))
            fixture.create_root(root, TOKEN, C_SHA)
            st = root.lstat()
            self.assertEqual((st.st_mode & 0o777, st.st_uid), (0o700, os.getuid()))
            self.assertEqual(json.loads((root / fixture.MARKER).read_text()), {'token': TOKEN, 'sourceSha': C_SHA})
            fixture.check_root(root, TOKEN, C_SHA)
            with self.assertRaises(RuntimeError):  # proven absent first: an existing one is preserved
                fixture.create_root(root, TOKEN, C_SHA)
            self.assertEqual(sorted(p.name for p in root.iterdir()), [fixture.MARKER])
            other = fixture.fixture_root('owned-' + 'f' * 12)
            other.symlink_to(tmp)
            with self.assertRaises(RuntimeError):
                fixture.create_root(other, 'owned-' + 'f' * 12, C_SHA)
            root.chmod(0o755)
            with self.assertRaises(ValueError):
                fixture.check_root(root, TOKEN, C_SHA)
            root.chmod(0o700)
            with self.assertRaises(ValueError):
                fixture.check_root(root, 'owned-' + 'e' * 12, C_SHA)
            with self.assertRaises(ValueError):  # only directly under the fixed parent
                fixture.create_root(Path(tmp) / 'sub' / ('devbox-s7-fixture-' + TOKEN), TOKEN, C_SHA)

    def test_parents_proven_absent(self):
        with tempfile.TemporaryDirectory() as tmp:
            home = Path(tmp) / 'home'
            (home / '.config').mkdir(parents=True)
            with patch.object(fixture, 'HOME', home), patch.object(fixture, 'UNIT', home / '.config/systemd/user'):
                candidates = {str(p) for p in fixture.parent_candidates()}
                absent = fixture.absent_parents()
            for name in ('.local/share/devbox', '.local/state/devbox', '.config/systemd/user/sockets.target.wants',
                         '.config/systemd/user/default.target.wants', '.config/systemd/user', '.local'):
                self.assertIn(str(home / name), candidates)
                self.assertIn(str(home / name), absent)
            self.assertNotIn(str(home / '.config'), absent)
            self.assertNotIn(str(home), candidates)
            self.assertFalse(any(Path(p).is_relative_to(home / '.config/devbox-accept') for p in candidates))  # accept paths are not parents
            depth = [len(Path(p).parts) for p in absent if Path(p).is_relative_to(home)]
            self.assertEqual(depth, sorted(depth, reverse=True))  # deepest first
