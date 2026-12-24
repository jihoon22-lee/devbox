import daemon_close_rows
import daemon_case_helpers
import agent_observations
from pathlib import Path
from unittest.mock import patch
import agents_live
import common
import daemon_rows
import evidence
import fixture
import json
import os
import shutil
import tempfile
import unittest
import wsl_daemon
from test_s7_agent_fakes import FakeAgents, FakeClose, RUN2_CODEX_EXIT, START_SCOPED, TrustRowsHelper, screen_pane
import test_s7_close
from test_s7_support import APPROVAL, CLAUDE_TRUST, Fake, FakeClock, NONCE, NO_LOCK, answers, wsl_owned


class FixR2TrustRows(TrustRowsHelper, unittest.TestCase):
    """Round 2 items 3 and 4 (Ruling 85, N2; the bound is 7.0 s since Ruling 86): the trust rows' (b) bound is measured
    from the first capture that showed the trust screen, hook-detected waits keep 2 s, and `checks` is in the evidence. A tool that ends before its trust screen
    is NOT_RUN with the toolExit sentence and its last screen lines. The codex hash is read before agents.create, and the
    claude flag and the codex hash are recorded on every path."""

    def test_bound_is_from_the_first_trust_screen(self):
        # The trust screen appears 1.0 s after the start. `waiting` 6.6 s after it (the product's "2 to about 6 s", with a
        # third watcher tick: review 3 R3-I1) is within 7.0 s; 7.4 s after it is not.
        screens = lambda now: CLAUDE_TRUST if now >= 1001.0 else ''
        for after, status in ((7.6, 'PASS'), (8.4, 'FAIL')):
            live = self.live(screens, waiting_after=after)
            live.pane.begin('H1X-TRUST')
            agents_live.trust_row(live, 'H1X-TRUST', 'claude', {'id': 'a1'}, self.client, {})
            row = self.row('H1X-TRUST')
            self.assertEqual(row['status'], status, after)
            self.assertEqual(row['attentionBoundSeconds'], agents_live.TIMEOUTS['trustAttention'])
            self.assertEqual(row['checks'], [{'attention': status == 'PASS', 'send': True, 'mcp': True, 'mcpRefused': True, 'input0': True}])
        self.assertEqual(agents_live.TIMEOUTS['trustAttention'], 7.0)

    def test_hook_waits_keep_two_seconds(self):
        live = self.live(lambda now: APPROVAL, waiting_after=2.5)
        live.pane.begin('P1')  # claude's permission prompt, which its hook reports (P1X's codex overlay is output-detected)
        checks = agents_live.waiting_checks(live, 'P1', 'claude', 'a1', 't2', self.client)
        self.assertFalse(checks['attention'])
        self.assertEqual(live.data['P1']['checks'], [checks])
        self.assertEqual(agents_live.TIMEOUTS['attention'], 2)

    def test_checks_recorded_when_nothing_is_sent(self):
        live = self.live(lambda now: CLAUDE_TRUST)
        live.pane.begin('H1X-TRUST')
        agents_live.trust_row(live, 'H1X-TRUST', 'claude', {'id': 'a1'}, self.client, {})
        self.assertEqual(self.row('H1X-TRUST')['checks'], [{'attention': False, 'send': False, 'mcp': False, 'mcpRefused': False, 'input0': False}])

    def test_tool_exit_before_the_trust_screen(self):
        live = self.live(lambda now: '\n'.join(RUN2_CODEX_EXIT))
        live.pane.begin('H2X-TRUST')
        self.assertFalse(agents_live.trust_row(live, 'H2X-TRUST', 'codex', {'id': 'a1'}, self.client, {}, config_before='h0'))
        row = self.row('H2X-TRUST')
        self.assertEqual((row['status'], row['reason']), ('NOT_RUN', evidence.ROW_TEXT['H2X-TRUST.toolExit'].format(code=1)))
        self.assertEqual(evidence.ROW_TEXT['H2X-TRUST.toolExit'], '도구가 신뢰 화면을 보이기 전에 끝났다(종료 코드 {code}). 마지막 화면 줄을 증거에 남겼다.')
        self.assertEqual(evidence.ROW_TEXT['H1X-TRUST.toolExit'], evidence.ROW_TEXT['H2X-TRUST.toolExit'])
        self.assertEqual(row['toolExit'], {'code': 1, 'lastLines': agents_live.redact(RUN2_CODEX_EXIT[:5])})
        self.assertEqual(row['configSha256'], {'before': 'h0', 'after': None, 'unchanged': False})  # no config file in the temp home
        self.assertLess(self.tmux.clock.now - 1000.0, agents_live.TIMEOUTS['screen'])  # it did not wait out the 30 s
        self.assertNotIn('agents.send', self.calls)
        # An ended task with no end line on the pane: the code comes from the task's reason.
        live = self.live(lambda now: 'codex\n', task={'state': 'failed', 'reason': 'exit:2', 'toolExited': True})
        live.pane.begin('H1X-TRUST')
        agents_live.trust_row(live, 'H1X-TRUST', 'claude', {'id': 'a1'}, self.client, {})
        row = self.row('H1X-TRUST')
        self.assertEqual((row['reason'], row['toolExit']['code']), (evidence.ROW_TEXT['H1X-TRUST.toolExit'].format(code=2), 2))
        self.assertEqual(row['trustEntryPresent'], {'project': False, 'worktree': False})
        self.assertFalse(row['trustFlagSet'])

    def test_absent_path_records_the_flag_and_the_hash(self):
        for tool, case in (('claude', 'H1X-TRUST'), ('codex', 'H2X-TRUST')):
            live = self.live(lambda now: 'still starting\n')
            live.pane.begin(case)
            agents_live.trust_row(live, case, tool, {'id': 'a1'}, self.client, {}, config_before='h0' if tool == 'codex' else None)
            row = self.row(case)
            self.assertEqual((row['status'], row['reason']), ('NOT_RUN', evidence.ROW_TEXT[case + '.absent']), tool)
            if tool == 'claude':
                self.assertEqual((row['trustEntryPresent'], row['trustFlagSet']), ({'project': False, 'worktree': False}, False))
            else:
                self.assertEqual(row['configSha256'], {'before': 'h0', 'after': None, 'unchanged': False})

    def test_codex_hash_is_read_before_create(self):
        live = self.live(lambda now: '\n'.join(RUN2_CODEX_EXIT))
        live.codex_config_sha256 = lambda: self.calls.append('hash') or 'h0'
        with patch.object(agent_observations, 'require_lock', NO_LOCK):
            agents_live.codex_block(live, {'H2X-TRUST'}, self.client)
        self.assertLess(self.calls.index('hash'), self.calls.index('agents.create'))
        self.assertEqual(self.row('H2X-TRUST')['configSha256']['before'], 'h0')


class FixR2ToolBinary(TrustRowsHelper, unittest.TestCase):
    """Round 2 item 5 (P-DEF-1 evidence): from the owned start.sh (crates/agents/src/prepare.rs:220, start.rs:28-136)
    only the `export PATH=` lines, the program the tool line runs, and the realpath of <PATH-front folder>/<program> for
    a bare name. Never executed; nothing else is recorded."""

    def test_shapes(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        front = Path(tmp.name) / 'node' / 'bin'
        front.mkdir(parents=True)
        (Path(tmp.name) / 'codex.js').write_text('x')
        (front / 'codex').symlink_to(Path(tmp.name) / 'codex.js')
        parsed = agents_live.start_script_binary(START_SCOPED.replace('{front}', str(front)))
        self.assertEqual(parsed, {'pathLines': ["export PATH='%s':\"$PATH\"" % front], 'program': 'codex',
                                  'resolved': os.path.realpath(Path(tmp.name) / 'codex.js')})
        shared = START_SCOPED.replace("export PATH='{front}':\"$PATH\"", "export PATH=\"$PATH\":'/usr/bin'").replace(
            '-- codex -c', "-- '/usr/bin/codex' -c")
        self.assertEqual(agents_live.start_script_binary(shared), {'pathLines': ["export PATH=\"$PATH\":'/usr/bin'"], 'program': '/usr/bin/codex',
                                                                   'resolved': None})
        bare = START_SCOPED.replace("export PATH='{front}':\"$PATH\"\n", '').replace(
            "systemd-run --user --scope --quiet --expand-environment=no --unit 'devbox-accept-agent-a1-1.scope' -- ", '')
        self.assertEqual(agents_live.start_script_binary(bare), {'pathLines': [], 'program': 'codex', 'resolved': None})
        self.assertEqual(agents_live.start_script_binary('#!/bin/sh\necho x\n')['program'], None)

    def test_read_once_per_real_tool_task(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        home = Path(tmp.name)
        script = home / '.local/share/devbox/accept/agents/a1/start.sh'
        script.parent.mkdir(parents=True)
        script.write_text(START_SCOPED.replace('{front}', '/opt/x/bin') + 'export PATH=secret\n')
        m = {'nonce': NONCE, 'terminalIds': [], 'agents': {}}
        get = {'id': 'a1', 'state': 'preparing'}
        live = agents_live.Live(lambda method, params: dict(get), lambda: m, lambda *a, **k: None, home, answers(), NONCE, screen_pane('')[0], None,
                                clock=FakeClock(), home=home)
        live.task_tools['a1'], live.task_cases['a1'] = 'codex', 'H2X-TRUST'
        live.get('a1')
        self.assertNotIn('H2X-TRUST', live.data)  # no terminal yet
        get['terminalId'] = 't2'
        live.get('a1')
        script.write_text('changed\n')
        live.get('a1')
        self.assertEqual(live.data['H2X-TRUST']['toolBinary'], [{'agentId': 'a1', 'tool': 'codex', 'program': 'codex',
                                                                 'pathLines': ["export PATH='/opt/x/bin':\"$PATH\"", '[redacted]'],
                                                                 'resolved': '/opt/x/bin/codex'}])
        live.task_tools['b2'], live.task_cases['b2'] = 'pi', 'H4'
        live.read_tool_binary('b2')
        self.assertIn('error', live.data['H4']['toolBinary'][0])  # a missing file is recorded, never raised
        live.read_tool_binary('../a1')
        live.read_tool_binary('zz')
        self.assertEqual(set(live.data), {'H2X-TRUST', 'H4'})  # unknown ids are never read

    def test_tool_exit_row_keeps_the_binary(self):
        # Run 2's H2X-TRUST: the codex that exited is exactly what P-DEF-1 needs on record.
        live = self.live(lambda now: '\n'.join(RUN2_CODEX_EXIT))
        script = self.root / '.local/share/devbox/accept/agents/a1/start.sh'
        script.parent.mkdir(parents=True)
        script.write_text(START_SCOPED.replace('{front}', '/home/u/.local/lib/node-v24.18.0-linux-x64/bin'))
        live.task_tools['a1'], live.task_cases['a1'] = 'codex', 'H2X-TRUST'
        live.pane.begin('H2X-TRUST')
        agents_live.trust_row(live, 'H2X-TRUST', 'codex', {'id': 'a1'}, self.client, {}, config_before='h0')
        binary = self.row('H2X-TRUST')['toolBinary'][0]
        self.assertEqual((binary['program'], binary['resolved']), ('codex', '/home/u/.local/lib/node-v24.18.0-linux-x64/bin/codex'))


class FixR2Probe(unittest.TestCase):
    """Round 2 item 6: CS4 flags any descendant whose argv holds `devbox-probe` (the probe's $0, command_path.rs:181) or an
    agent CLI `--version`; `bash -i -c` stays flagged too (matrix CS4 (a))."""

    def test_both_shapes(self):
        script = 'printf "\\036%s\\036" "$(command -v -- "$1")"'
        flagged = lambda *argv: wsl_daemon.flagged([w.encode() for w in argv])
        self.assertEqual(flagged('bash', '-lic', script, 'devbox-probe', 'codex'), 'devbox-probe')  # probe_command's argv
        self.assertEqual(flagged('/usr/bin/sh', '-c', script, 'devbox-probe', 'pi'), 'devbox-probe')  # no bash -ic at all
        self.assertIn('antigravity', wsl_owned.PROFILES)
        self.assertEqual(flagged('/usr/bin/agy', '--version'), 'agy --version')
        self.assertEqual(flagged('/home/u/.local/bin/codex', '--version'), 'codex --version')
        self.assertEqual(flagged('bash', '-i', '-c', 'claude --version'), 'bash -ic')
        for argv in (('bash', '-lc', 'true'), ('tmux', '-V'), ('/usr/bin/git', 'version'), ('bash', '-c', 'echo devbox-probes')):
            self.assertIsNone(flagged(*argv), argv)


class FixR2ClRows(unittest.TestCase):
    """Round 2 items 7 and 8 on the designed paths, with one preview right before each action as round 1 pinned."""
    ACTIONS, READS, previewed = test_s7_close.FixClRows.ACTIONS, test_s7_close.FixClRows.READS, test_s7_close.FixClRows.previewed

    def run_rows(self, name, pane=None):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = self.root = Path(tmp.name)
        for project in ('P-CL', 'P-SUB'):
            (root / project).mkdir()
        (root / 'P-CL' / '.devbox').mkdir()
        (root / 'P-CL' / '.devbox' / 'devbox.toml').write_text(fixture.P_CL_TOML)
        m = {'nonce': NONCE, 'projectPaths': {'P-CL': str(root / 'P-CL'), 'P-SUB': str(root / 'P-SUB'), 'sub-src': str(root / 'sub-src')},
             'projectIdByName': {'P-CL': 'id-p-cl', 'P-SUB': 'id-p-sub'}}
        daemon = FakeClose(root)
        rows = daemon_rows.DaemonRows(daemon, lambda: m, lambda *a, **k: None, root, 'wsl-fresh', pane=pane, clock=FakeClock())
        with patch.object(daemon_close_rows, 'require_lock', NO_LOCK), patch.object(daemon_case_helpers, 'git_owned', lambda path, *args, **kw: daemon.git(path, args)):
            getattr(rows, name)()
        return daemon, json.loads((root / 'cases' / (name.upper() + '.json')).read_text()), root

    def test_cl1_designed_paths(self):
        daemon, row, root = self.run_rows('cl1')
        tree = lambda n: str(root / 'P-CL-agents' / ('s7-%s-%d' % (NONCE, n)))
        ctx = common.trust_context
        self.assertEqual(self.previewed(daemon), [
            ctx('id-p-cl', 'create', worktree=True), ctx('id-p-cl', 'merge', agent_id='a1'),  # (a)
            ctx('id-p-cl', 'create', worktree=True), ctx('id-p-cl', 'discard', agent_id='a2'),  # (d)
            ctx('id-p-cl', 'discard', agent_id='a2'),  # confirm the teardown output
            ctx('id-p-cl', 'create', worktree=True), ctx('id-p-cl', 'merge', agent_id='a3'),  # (c)
            ctx('id-p-cl', 'create', worktree=True), ctx('id-p-cl', 'discard', agent_id='a4'),  # record only: refused
            ctx('id-p-cl', 'discard', agent_id='a4'),  # after the fix
            ctx('id-p-cl', 'discard', agent_id='a4'),  # confirm the teardown output
            ctx('id-p-cl', 'cleanup', worktrees=[tree(502)])])  # (b): exactly (c)'s folder
        self.assertEqual((row['status'], row['parts']), ('PASS', {'a': True, 'b': True, 'c': True, 'd': True}))
        self.assertEqual(row['c']['cleanupError'], json.dumps({'code': 'agents.teardown_failed', 'detail': {'index': 1, 'exit_code': 3}}))
        record = row['failingDiscard']
        self.assertEqual((record['discard']['code'], record['stateAfter10s'], record['afterFix']['state']), ('agents.teardown_failed', 'review', 'closed'))
        for result in (row['d'], record['afterFix']):
            self.assertEqual(result['beforeRetry']['discard']['code'], 'agents.state_changed')
            self.assertTrue(result['beforeRetry']['retained'])
        self.assertEqual({t['state'] for t in daemon.tasks.values()}, {'closed'})
        self.assertNotIn('exit 3', (root / 'P-CL' / '.devbox' / 'devbox.toml').read_text())  # left passing for CL2 and the cleanup
        self.assertEqual(daemon.registered, {tree(500)})
        self.assertEqual((Path(tree(500)) / 's7-teardown.txt').read_bytes(), b's7\n')
        self.assertIn(daemon.tasks['a1']['branch'], daemon.branches)
        self.assertEqual(json.loads(row['a']['cleanupError'])['code'], 'agents.worktree_dirty')
        self.assertNotIn(tree(500), row['c']['candidates']['worktrees'])
        self.assertNotIn(daemon.tasks['a1']['branch'], row['c']['candidates']['branches'])

    def test_cl1_detects_discarded_or_modified_automatic_cleanup_output(self):
        original = FakeClose.agents_merge

        def corrupt(daemon, params):
            response = original(daemon, params)
            if params['id'] == 'a1':
                output = Path(response['worktreePath']) / 's7-teardown.txt'
                if output.is_file():
                    output.write_text('other data')
            return response

        with patch.object(FakeClose, 'agents_merge', corrupt):
            _, row, _ = self.run_rows('cl1')
        self.assertEqual(row['status'], 'FAIL')
        self.assertFalse(row['parts']['a'])

    def test_cl1_rejects_a_folder_without_its_worktree_registration(self):
        merge = FakeClose.agents_merge

        def unregister(daemon, params):
            task = merge(daemon, params)
            if params['id'] == 'a1':
                daemon.registered.discard(task['worktreePath'])
            return task

        with patch.object(FakeClose, 'agents_merge', unregister):
            _, row, _ = self.run_rows('cl1')
        self.assertEqual(row['status'], 'FAIL')
        self.assertFalse(row['parts']['a'])

    def test_cl1_does_not_confirm_unexpected_teardown_output(self):
        original = FakeClose.teardown

        def unexpected(daemon, task):
            result = original(daemon, task)
            if task['id'] == 'a2':
                (Path(task['worktreePath']) / 's7-teardown.txt').write_text('unexpected')
            return result

        with patch.object(FakeClose, 'teardown', unexpected):
            daemon, row, _ = self.run_rows('cl1')
        self.assertFalse(row['parts']['d'])
        self.assertEqual([p['id'] for m, p in daemon.calls if m == 'agents.discard'].count('a2'), 1)

    def test_cl1_restores_the_passing_teardown_on_error(self):
        original = FakeAgents.agents_review

        def broken(daemon, params):
            if daemon.failing():
                raise RuntimeError('review broke')
            return original(daemon, params)
        with patch.object(FakeClose, 'agents_review', broken):
            with self.assertRaises(RuntimeError):
                self.run_rows('cl1')
        self.assertNotIn('exit 3', (self.root / 'P-CL' / '.devbox' / 'devbox.toml').read_text())  # a mid-row error leaves it passing

    def test_cl3_needs_positive_submodule_evidence_before_merge_or_terminal_input(self):
        for check in ({'hasSubmodules': False, 'submodules': 'none'}, {'hasSubmodules': True},
                      {'hasSubmodules': True, 'submodules': 'unknown'}, {'hasSubmodules': False, 'submodules': 'present'}):
            with self.subTest(check=check), patch.object(FakeClose, 'agents_discard_check', lambda _d, _p: check):
                daemon, row, _ = self.run_rows('cl3')
                self.assertEqual(row['status'], 'FAIL')
                self.assertFalse(row['parts']['c'])
                self.assertTrue({'terminal.create', 'agents.merge', 'agents.cleanup'}.isdisjoint(m for m, _ in daemon.calls))

    def test_cl3_never_types_on_blank_or_unstable_shell_and_closes_the_terminal(self):
        for blank in (True, False):
            with self.subTest(blank=blank):
                writes, captures = [], []
                def capture(tid):
                    captures.append(tid)
                    return [] if blank else [str(len(captures))]
                pane = Fake(begin=lambda _: None, capture=capture, enter_allowed=lambda *a: False,
                            type_text=lambda *a, **k: writes.append('text'), key=lambda *a, **k: writes.append('key'))
                daemon, row, _ = self.run_rows('cl3', pane=pane)
                self.assertEqual(writes, [])
                self.assertEqual([m for m, _ in daemon.calls].count('terminal.close'), 1)
                self.assertFalse(row['shell']['typed'])
                self.assertEqual(row['status'], 'FAIL')

    def test_cl3_keeps_its_folder_for_the_refusal(self):
        typed = []
        holder = {}

        def enter(tid, key, rule=None, project=None):
            typed.append(key)
            holder['daemon'].registered.discard(holder['tree'])
            shutil.rmtree(holder['tree'])
        pane = Fake(begin=lambda case: typed.append(case), type_text=lambda tid, text, cl3_folder=None: typed.append(text), key=enter,
                    capture=lambda tid, tool=None: ['fixture $ '], enter_allowed=lambda tid, rule: rule == 'command')
        original = FakeClose.agents_create

        def create(self, params):
            reply = original(self, params)
            holder.update(daemon=self, tree=reply['worktreePath'])
            return reply
        with patch.object(FakeClose, 'agents_create', create):
            daemon, row, root = self.run_rows('cl3', pane=pane)
        folder = str(root / 'P-SUB-agents' / ('s7-%s-500' % NONCE))
        self.assertEqual(typed, ['CL3', "git worktree remove --force '%s'" % folder, 'Enter'])
        self.assertEqual(json.loads(row['closed']['cleanupError'])['code'], 'agents.worktree_has_submodules')
        self.assertEqual(row['candidates']['submodules'], [folder])
        self.assertEqual(row['cleanup']['code'], 'agents.worktree_has_submodules')
        self.assertIn("git worktree remove --force '%s'" % folder, row['cleanup']['appMessage'])
        self.assertIn('Git이 무시하는 파일도 함께 삭제됩니다.', row['cleanup']['appMessage'])
        self.assertIn('필요한 파일은 미리 작업 폴더 밖에 보관하세요.', row['cleanup']['appMessage'])
        self.assertEqual(row['shell'], {'before': {'folderExists': True, 'listed': True}, 'typed': True, 'echoed': True, 'listedAfter': False,
                                        'folderExists': False})
        self.assertEqual((row['status'], row['parts']), ('NOT_RUN', {'a': True, 'b': True, 'c': True}))
        methods = [c[0] for c in daemon.calls]
        self.assertNotIn('agents.discard', methods)
        self.assertLess(methods.index('agents.discard_check'), methods.index('agents.merge'))

    def test_cl3_needs_the_folder_before_the_command(self):
        typed = []
        pane = Fake(begin=lambda case: typed.append(case), type_text=lambda *a, **k: typed.append('text'), key=lambda *a, **k: typed.append('key'))
        original = FakeClose.agents_merge

        def merge_and_remove(self, params):
            reply = original(self, params)
            self.remove(self.tasks[params['id']])  # as if the folder were already gone (run 2's discard)
            return reply
        with patch.object(FakeClose, 'agents_merge', merge_and_remove):
            daemon, row, root = self.run_rows('cl3', pane=pane)
        self.assertEqual(typed, [])  # nothing typed on a folder that is not there
        self.assertEqual(row['status'], 'FAIL')
        self.assertFalse(row['parts']['a'])
        self.assertFalse(row['parts']['b'])
