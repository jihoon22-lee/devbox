from pathlib import Path
from unittest.mock import patch
import agents_live
import ast
import common
import driver
import evidence
import fixture
import hashlib
import json
import re
import subprocess
import teardown
import tempfile
import tomllib
import unittest
import validate
import w1_windows
import wsl_daemon
import test_s7_daemon
from test_s7_support import BASE, BASELINE_SHA, C_SHA, Fake, WORKTREE, answers, candidate_sha, matrix, wsl_owned


class FixtureTests(unittest.TestCase):
    def test_plan_both_modes(self):
        for mode, root in (('windows', 'C:\\dev\\devbox-s7-accept-x1'), ('wsl', None)):
            for upgrade in (False, True):
                plan = fixture.fixture_plan(C_SHA, 'owned-123456abcdef', mode, root, home=Path('/h'), upgrade=upgrade)
                fixture.validate_plan(plan)
                config = tomllib.loads(plan['configText'])
                self.assertIs(config['mcp']['write'], True)
                self.assertIs(config['agents']['cleanup_after_close'], True)
                self.assertEqual(config['agents']['profiles'], [fixture.PROFILE])
                self.assertNotIn('windows', config)
                names = set(plan['projectPaths'])
                self.assertEqual('P-U1' in names, upgrade)
                self.assertEqual({'P-WIN', 'P-A4'} <= names, mode == 'windows')
                if mode == 'windows':
                    self.assertEqual(tomllib.loads(plan['configLocalText']), {'windows': {'root': root}})
                else:
                    self.assertIsNone(plan['configLocalText'])
        plan = fixture.fixture_plan(C_SHA, 'owned-123456abcdef', 'wsl', home=Path('/h'))
        for bad in [dict(plan, configLocalText='[windows]\nroot = "C:\\\\dev\\\\devbox-s7-accept-x"\n'),
                    dict(plan, configText=plan['configText'].replace('write = true', 'write = false')),
                    dict(plan, configText=plan['configText'] + '[windows]\nroot = "C:\\\\x"\n'),
                    dict(plan, projectPaths=dict(plan['projectPaths'], extra='/e/x'))]:
            with self.assertRaises(ValueError):
                fixture.validate_plan(bad)
        for root in ['C:\\dev', 'D:\\dev\\devbox-s7-accept-x', 'C:\\dev\\devbox-s' + '6-accept-x']:
            with self.assertRaises(ValueError, msg=root):
                fixture.fixture_plan(C_SHA, 'owned-123456abcdef', 'windows', root)
        with self.assertRaises(ValueError):
            fixture.fixture_plan(C_SHA, 'owned-123456abcdef', 'wsl', 'C:\\dev\\devbox-s7-accept-x')

    def test_projects_have_local_identity_and_fixed_texts(self):
        with tempfile.TemporaryDirectory() as tmp:
            calls = []
            fixture.make_project(Path(tmp) / 'P-WIN', fixture.project_files('P-WIN'), run=lambda argv, **kw: calls.append((argv, kw)))
            argv = [c[0] for c in calls]
            self.assertEqual(argv[0][:5], ['git', 'init', '-q', '-b', 'main'])
            for key, value in fixture.IDENTITY:
                self.assertIn(['git', '-C', str(Path(tmp) / 'P-WIN'), 'config', key, value], argv)
            self.assertFalse(any('--global' in a for a in argv))
            self.assertTrue(all(c[1]['env'] == fixture.GIT_ENV for c in calls))
            toml = tomllib.loads((Path(tmp) / 'P-WIN/.devbox/devbox.toml').read_text())
            entries = toml['task'] + toml['service']
            self.assertEqual(sorted(e['id'] for e in entries), ['s7w1a', 's7w1b', 's7w1e', 's7w1h', 's7w1u', 's7w1x'])
            self.assertTrue(all(e['target'] == 'windows' for e in entries))
        self.assertEqual(tomllib.loads(fixture.P_SV_TOML)['service'][0]['id'], 's7sv1')
        self.assertEqual(len(tomllib.loads(fixture.P_CL_TOML)['agent']['teardown']), 1)
        self.assertEqual(fixture.project_files('P-TOOLS'), {'README.md': fixture.README})

    def test_accept_paths_are_accept_only(self):
        self.assertIn(fixture.HOME / 'devbox-accept-work', fixture.accept_paths())
        self.assertNotIn(fixture.HOME / 'devbox-work', fixture.accept_paths())
        for path in fixture.accept_paths():
            self.assertIn('accept', str(path))
            self.assertNotRegex(str(path), r'devbox@|/devbox/prod|devbox-tmux@')

    @unittest.skipUnless(Path(WORKTREE).is_dir(), 'worktree absent')
    def test_bind_and_verify_source(self):
        cand = candidate_sha()
        binding = fixture.bind_source(WORKTREE, cand, BASELINE_SHA)
        self.assertEqual((binding['candidate']['version'], binding['baseline']['version']), (tomllib.loads(common.git(WORKTREE, 'show', cand + ':Cargo.toml').decode())['workspace']['package']['version'], '1.0.0-rc.1'))
        self.assertIn(wsl_daemon.DEPLOY_CORE, binding['candidate']['files'])
        self.assertIn(wsl_daemon.DEPLOY_PLATFORM, binding['baseline']['files'])
        with tempfile.TemporaryDirectory() as tmp:
            target = Path(tmp) / 'source-binding.json'
            with patch.object(fixture, 'BINDING_FILE', target):
                with self.assertRaises(ValueError):
                    fixture.verify_source(WORKTREE, cand)  # UNBOUND
                common.dump(target, fixture.bind_source(WORKTREE, cand))
                self.assertEqual(fixture.verify_source(WORKTREE, cand)['candidate']['sha'], cand)
                with self.assertRaises(ValueError):
                    fixture.verify_source(WORKTREE, cand, BASELINE_SHA)
                tampered = json.loads(target.read_text())
                tampered['candidate']['files']['crates/cli/src/setup.rs'] = '0' * 64
                common.dump(target, tampered)
                with self.assertRaises(ValueError):
                    fixture.verify_source(WORKTREE, cand)


class CleanupOwnership(unittest.TestCase):
    def test_worktrees(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp) / 'owned-123456abcdef'
            (root / 'P-CL/.git').mkdir(parents=True)
            good = str(root / 'P-CL-agents' / 'x')
            m = {'fixtureRoot': str(root), 'projectPaths': {'P-CL': str(root / 'P-CL'), 'P-SV': str(root / 'P-SV')}, 'agentWorktrees': [good]}
            self.assertEqual(wsl_owned.owned_worktrees(m, lambda p: [str(p), good]), [(root / 'P-CL', Path(good))])
            for bad in (str(root / 'P-CL-agents' / 'unrecorded'), str(Path(tmp) / 'elsewhere')):
                with self.assertRaises(ValueError):
                    wsl_owned.owned_worktrees(dict(m, agentWorktrees=[good, str(Path(tmp) / 'elsewhere')]), lambda p: [str(p), bad])

    def cleanup_env(self, units, m, tmp):
        calls = []
        run = lambda argv, **kw: calls.append(argv) or Fake(returncode=0, stdout='', stderr='')
        state = lambda name: {'LoadState': 'loaded' if name in units else 'not-found', 'ActiveState': 'failed' if name in units else 'inactive'}
        listings = [list(units), []]
        patches = [patch.object(wsl_owned, 'accept_paths', lambda: []), patch.object(wsl_owned.subprocess, 'run', run),
                   patch.object(wsl_owned, 'parent_candidates', lambda: []),
                   patch.object(wsl_owned, 'unit_state', state), patch.object(wsl_owned, 'accept_runtime_units', lambda: listings.pop(0) if listings else [])]
        return calls, patches

    def test_accept_agent_socket_preflight_rejects_directories_and_links(self):
        import os
        self.assertIn(Path(f'/run/user/{os.getuid()}/devbox-accept-agents'), fixture.accept_paths())
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp) / 'sockets'
            with patch.object(fixture, 'AGENT_SOCKETS', folder), patch.object(fixture, 'accept_paths', return_value=[folder]):
                folder.mkdir()
                for _ in range(2):
                    with self.assertRaisesRegex(RuntimeError, 'Existing accept resources'):
                        fixture.inspect_accept_absent()
                    with self.assertRaises(FileExistsError):
                        fixture.create_agent_sockets({})
                    if not folder.is_symlink():
                        folder.rmdir()
                        folder.symlink_to(Path(tmp) / 'missing')

    def test_clean_and_interrupted_chat_hosts_and_foreign_entry(self):
        import socket
        from contextlib import ExitStack
        for state in ('clean', 'interrupted', 'foreign', 'marker', 'wrongGeneration', 'link'):
            with self.subTest(state=state), tempfile.TemporaryDirectory() as tmp, ExitStack() as stack:
                base = Path(tmp)
                folder = base / 'sockets'
                stack.enter_context(patch.object(fixture, 'FIXTURE_PARENT', base))
                stack.enter_context(patch.object(fixture, 'AGENT_SOCKETS', folder))
                token = 'owned-123456abcdef'
                root = fixture.fixture_root(token)
                fixture.create_root(root, token, C_SHA)
                path = base / ('ownership-' + token + '.json')
                agent = 'a' + '1' * 32
                scope = 'devbox-accept-agent-' + agent + '-1.scope'
                m = dict(channel='accept', token=token, sourceSha=C_SHA, absentBefore=[str(folder)], fixtureRoot=str(root),
                         agentIds=[agent], chatGeneration=1, socketPath=str(base / 'absent'), sealedPaths=[], pfCase='chatView')
                fixture.create_agent_sockets(m)
                self.assertEqual(folder.stat().st_mode & 0o777, 0o700)
                wsl_owned.seal(path, m)
                if state != 'clean':
                    with socket.socket(socket.AF_UNIX) as sock:
                        sock.bind(str(folder / ('1' * 12 + '-1.sock')))
                if state == 'foreign':
                    (folder / 'unexpected').touch()
                if state == 'marker':
                    (folder / fixture.MARKER).write_text('{}')
                if state == 'wrongGeneration':
                    m['chatGeneration'] = 2
                    common.dump(path, m)
                if state == 'link':
                    folder.rename(base / 'elsewhere')
                    folder.symlink_to(base / 'elsewhere')
                calls, patches = self.cleanup_env([scope], m, tmp)
                for p in patches:
                    stack.enter_context(p)
                stack.enter_context(patch.object(wsl_owned, 'accept_paths', return_value=[folder]))
                if state not in ('clean', 'interrupted'):
                    with self.assertRaises(ValueError):
                        wsl_owned.cleanup(path, m)
                    self.assertTrue((folder / ('1' * 12 + '-1.sock')).is_socket())
                else:
                    self.assertEqual(wsl_owned.cleanup(path, m)['status'], 'PASS')
                    self.assertTrue(any('stop' in call and scope in call for call in calls))
                    self.assertFalse(folder.exists())

    def test_cleanup_resets_only_recorded_units_and_refuses_unrecorded_scopes(self):
        rid = 'ab' * 16
        unit = 'devbox-accept-run-' + rid + '.service'
        with tempfile.TemporaryDirectory() as tmp, patch.object(fixture, 'FIXTURE_PARENT', Path(tmp)):
            token = 'owned-123456abcdef'
            root = fixture.fixture_root(token)
            path = Path(tmp) / ('ownership-' + token + '.json')
            m = {'channel': 'accept', 'token': token, 'sourceSha': C_SHA, 'absentBefore': [], 'runIds': [rid], 'agentIds': ['a1'], 'sealedPaths': [],
                 'fixtureRoot': str(root), 'createdFiles': [], 'projectPaths': {'P-CL': str(root / 'P-CL')}, 'socketPath': str(Path(tmp) / 'no.sock'),
                 'mcpProcesses': []}
            common.dump(path, m)

            def build():
                fixture.create_root(root, token, C_SHA)
                (root / 'P-CL').mkdir()
            build()
            calls, patches = self.cleanup_env([unit], m, tmp)
            for item in patches:
                item.start()
            try:
                self.assertEqual(wsl_owned.cleanup(path, m)['status'], 'PASS')
            finally:
                for item in patches:
                    item.stop()
            self.assertEqual([c for c in calls if 'reset-failed' in c], [['systemctl', '--user', 'reset-failed', unit]])
            self.assertFalse(root.exists())
            build()
            # A recorded task's scope is its own with the launch number and without one (a 1.0.x name).
            scopes = ['devbox-accept-agent-a1.scope', 'devbox-accept-agent-a1-2.scope']
            calls, patches = self.cleanup_env(scopes, m, tmp)
            for item in patches:
                item.start()
            try:
                self.assertEqual(wsl_owned.cleanup(path, m)['status'], 'PASS')
            finally:
                for item in patches:
                    item.stop()
            self.assertEqual(sorted(c[-1] for c in calls if 'stop' in c and c[-1] in scopes), sorted(scopes))
            self.assertEqual(sorted(c[-1] for c in calls if 'reset-failed' in c), sorted(scopes))
            build()
            for foreign in ('devbox-accept-agent-zz.scope', 'devbox-accept-run-' + 'cd' * 16 + '.service',
                            'devbox-accept-agent-b2-1.scope', 'devbox-accept-agent-a1-0.scope',
                            'devbox-accept-agent-a1-2-3.scope', 'devbox-accept-agent-a11.scope'):
                calls, patches = self.cleanup_env([foreign], m, tmp)
                for item in patches:
                    item.start()
                try:
                    with self.assertRaisesRegex(ValueError, 'Unrecorded accept jobs'):
                        wsl_owned.cleanup(path, m)
                finally:
                    for item in patches:
                        item.stop()
                self.assertFalse([c for c in calls if 'stop' in c or 'reset-failed' in c])
            self.assertTrue(root.exists())

    def test_tmux_restart_only_in_k1x(self):
        with tempfile.TemporaryDirectory() as tmp:
            fragment = Path(tmp) / 'devbox-accept-tmux@.service'
            fragment.write_bytes(wsl_owned.SETUP_MARKER + b'unit\n')
            row = {'path': str(fragment), 'kind': 'file', 'sha256': hashlib.sha256(fragment.read_bytes()).hexdigest()}
            m = {'flow': 'wsl-fresh', 'answers': answers(Q3=True), 'sealedPaths': [row]}
            state = lambda unit: {'FragmentPath': str(fragment), 'ActiveState': 'active', 'MainPID': '9', 'InvocationID': 'i'}
            calls = []
            run = lambda argv, **kw: calls.append(argv) or subprocess.CompletedProcess(argv, 0, b'', b'')
            for bad_m, case in ((m, 'C1'), (dict(m, flow='fresh'), 'K1X-TMUXUP'), (dict(m, answers=answers()), 'K1X-TMUXUP')):
                with self.assertRaises(ValueError):
                    wsl_owned.restart_tmux(bad_m, case, state=state, run=run)
            wsl_owned.restart_tmux(m, 'K1X-TMUXUP', state=state, run=run)
            self.assertEqual(calls, [['systemctl', '--user', 'restart', 'devbox-accept-tmux@accept.service']])
            fragment.write_bytes(b'changed\n')
            with self.assertRaises(ValueError):
                wsl_owned.restart_tmux(m, 'K1X-TMUXUP', state=state, run=run)
            self.assertEqual(len(calls), 1)

    def test_stage_cleanup_marker_and_entries(self):
        with tempfile.TemporaryDirectory() as tmp:
            stage = Path(tmp) / 'DevboxAccept-s7-stage-x'

            def build(extra=None, sub_extra=None):
                (stage / 'candidate').mkdir(parents=True)
                (stage / teardown.MARKER).write_text(json.dumps({'token': 'tok', 'sourceSha': C_SHA}))
                (stage / 'candidate/receipt.json').write_text('{}')
                (stage / 'candidate/Devbox Accept_1.0.0-rc.2_x64-setup.exe').write_bytes(b'x')
                (stage / 'settings.json.s7-backup').write_text('{}')
                if extra:
                    (stage / extra).write_text('x')
                if sub_extra:
                    (stage / 'candidate' / sub_extra).write_text('x')
            build()
            self.assertEqual(teardown.cleanup_stage(stage, 'other', C_SHA)['status'], 'FAIL')
            self.assertTrue(stage.exists())
            self.assertEqual(teardown.cleanup_stage(stage, 'tok', C_SHA)['status'], 'PASS')
            self.assertFalse(stage.exists())
            for extra, sub_extra in (('notes.txt', None), (None, 'evil.dll')):
                build(extra, sub_extra)
                self.assertEqual(teardown.cleanup_stage(stage, 'tok', C_SHA)['status'], 'FAIL')
                self.assertTrue(stage.exists())
                __import__('shutil').rmtree(stage)
            self.assertEqual(teardown.cleanup_stage(stage, 'tok', C_SHA)['removed'], False)

    def test_wsl_only_finalize_runs_no_native_operation(self):
        saved = {}
        ops = {'wsl_cleanup': lambda: {'status': 'PASS'}, 'fingerprint_wsl': lambda: {'w': 1}, 'absent_after': lambda: {'status': 'PASS', 'wsl': {}}}
        out = teardown.finalize({'status': 'EXECUTED', 'phases': []}, {'ownership': 'o', 'sides': ('wsl',), 'launched': True, 'installed': True,
                                                                       'staged': False}, {'wsl': {'w': 1}, 'windows': None}, ops,
                                lambda n, v: saved.__setitem__(n, v))
        self.assertEqual((out['status'], out['prodComparison']['status'], out['prodComparison']['sides']), ('EXECUTED', 'PASS', ['wsl']))
        self.assertEqual({r['action']: r['status'] for r in out['cleanup']}['windows'], 'NOT_RUN')
        self.assertEqual(out['acceptAbsentAfter'], {'status': 'PASS', 'wsl': {}})
        ops['fingerprint_wsl'] = lambda: {'w': 2}
        out = teardown.finalize({'status': 'EXECUTED'}, {'ownership': 'o', 'sides': ('wsl',)}, {'wsl': {'w': 1}}, ops, lambda n, v: None)
        self.assertEqual((out['status'], out['prodComparison']['status']), ('FAIL', 'FAIL'))


class TrustProbe(unittest.TestCase):
    def test_reads_rb_and_returns_only_a_bool_or_a_hash(self):
        with tempfile.TemporaryDirectory() as tmp:
            home = Path(tmp)
            (home / '.claude.json').write_text(json.dumps({'projects': {'/p': {'hasTrustDialogAccepted': True, 'token': 'secret'}, '/q': {}}}))
            (home / '.codex').mkdir()
            (home / '.codex/config.toml').write_bytes(b'model = "x"\n')
            modes = []
            real = open

            def spy(file, mode='r', *args, **kwargs):
                modes.append(mode)
                return real(file, mode, *args, **kwargs)
            with patch('builtins.open', spy):
                claude, codex = agents_live.trust_probe(home)
                self.assertIs(claude('/p'), True)
                self.assertIs(claude('/q'), False)
                self.assertIsNone(claude('/r'))
                self.assertEqual(codex(), hashlib.sha256(b'model = "x"\n').hexdigest())
            self.assertEqual(set(modes), {'rb'})
            empty = home / 'empty'
            empty.mkdir()
            claude, codex = agents_live.trust_probe(empty)
            self.assertIsNone(claude('/p'))
            self.assertIsNone(codex())
            self.assertEqual(validate.scan_tool_paths(validate.helpers()), [])


class ConsoleWindows(unittest.TestCase):
    def test_msaa_actions_are_exclusive_to_the_reviewed_source(self):
        name = 'mcp-msaa.ps1'
        original = (BASE / name).read_text(encoding='ascii')
        self.assertEqual(validate.scan_forbidden({name: original}), [])
        for action in ('.accDoDefaultAction(0)', '.set_accValue(0,value)'):
            self.assertEqual(original.count(action), 1)
            self.assertTrue(validate.scan_forbidden({name: original + '\n' + action}))
            for script in ('extra.ps1', 'extra.py', 'draft-steps.js'):
                self.assertTrue(validate.scan_forbidden({script: 'control' + action.upper()}), script)
        self.assertTrue(validate.scan_forbidden({name: original.replace('CheckInput();', '')}))

    def test_msaa_reader_is_bound_to_the_reviewed_helper(self):
        helper = 'mcp-msaa.ps1'
        unreviewed = '[DllImport("oleacc.dll")] static extern int AccessibleChildren();'
        self.assertTrue(validate.scan_user32({'native-window.ps1': unreviewed}))
        lines = validate.MCP_READER_LINES
        self.assertEqual([re.search(r'extern \w+ (\w+)\(', line)[1] for line in lines],
                         ['EnumChildWindows', 'IsChild', 'AccessibleObjectFromWindow',
                          'WindowFromAccessibleObject', 'AccessibleChildren'])
        code = '\n'.join(lines)
        self.assertEqual(validate.scan_user32({helper: code}), [])
        for name in ('other.ps1', 'mcp-owner.ps1', 'mcp-msaa.py'):
            for line in lines:
                self.assertTrue(validate.scan_user32({name: line}), (name, line))
        for line in lines:
            for altered in (code.replace(line, ''), code + '\n' + line,
                            code.replace(line, line.replace(')]', ',EntryPoint="Other")]')),
                            code.replace(line, line.replace('dll"', 'dll"\n'))):
                self.assertTrue(validate.scan_user32({helper: altered}), altered)
        for call in ('[DllImport("OLEACC")] static extern void Other();',
                     '[DllImport(\n"oleacc.dll")] static extern int Other();',
                     '[DllImport("user32.dll")] static extern void Write();'):
            self.assertTrue(validate.scan_user32({helper: code + '\n' + call}), call)

    def test_only_read_only_user32(self):
        text = (BASE / 'native-observe.ps1').read_text()
        self.assertEqual(sorted(re.findall(r'\[DllImport\("user32\.dll"[^\]]*\)\]\s*static extern \w+ (\w+)\(', text)),
                         ['EnumWindows', 'GetClassName', 'GetWindowThreadProcessId', 'IsWindowVisible'])
        self.assertEqual(text.count('DllImport'), 4)
        window = (BASE / validate.WINDOW_POST_FILE).read_text()
        self.assertEqual(sorted(re.findall(r'\[DllImport\("user32\.dll"[^\]]*\)\]\s*static extern \w+ (\w+)\(', window)),
                         ['EnumWindows', 'GetClassName', 'GetLastInputInfo', 'GetWindow', 'GetWindowLong', 'GetWindowText', 'GetWindowThreadProcessId',
                          'IsIconic', 'IsWindow', 'IsWindowVisible', 'PostMessage'])
        self.assertEqual(window.count('DllImport'), 12)  # and kernel32 GetTickCount, for the input time
        self.assertIn('[DllImport("kernel32.dll")] static extern uint GetTickCount();', window)
        reader = (BASE / 'mcp-owner.ps1').read_text()
        self.assertEqual(sorted(re.findall(r'\[DllImport\("user32\.dll"[^\]]*\)\]\s*static extern \w+ (\w+)\(', reader)),
                         ['EnumWindows', 'GetClassName', 'GetLastInputInfo', 'GetWindow', 'GetWindowLong', 'GetWindowText',
                          'GetWindowThreadProcessId', 'IsIconic', 'IsWindow', 'IsWindowVisible'])
        self.assertEqual(reader.count('DllImport'), 11)
        self.assertIn('[DllImport("kernel32.dll")] static extern uint GetTickCount();', reader)
        self.assertEqual(validate.scan_user32(validate.helpers()), [])
        for path in BASE.glob('*.ps1'):
            source = path.read_text()
            if path.name not in ('native-observe.ps1', 'mcp-owner.ps1', 'mcp-msaa.ps1', validate.WINDOW_POST_FILE):
                self.assertNotIn('user32', source, path.name)
            for name in ('SendMessage', 'PostMessage', 'SetForegroundWindow', 'SendInput', 'keybd_event', 'mouse_event'):
                if name == 'PostMessage' and path.name == validate.WINDOW_POST_FILE:
                    continue  # 1.0.1 A8: its three fixed posts, pinned line by line by validate.scan_window_posts
                self.assertNotIn(name, source, path.name)
        self.assertEqual(validate.scan_window_posts(validate.helpers()), [])
        self.assertEqual(w1_windows.run_token('C:\\dev\\devbox-s7-accept-240f00aa-1234abcd'), '240f00aa-1234abcd')
        with self.assertRaises(ValueError):
            w1_windows.run_token('C:\\dev\\other')


class Locking(unittest.TestCase):
    ENTRY = {'wsl_daemon.py': ('install_binary', 'setup', 'startup_doctor'), 'agent_observations.py': ('run_block',), 'agents_live.py': ('u1_prepare', 'u1_rows'),
             'daemon_rows.py': ('c1', 'cs3', 'cs4', 'cs5', 'sv1', 'nt1', 'cs10', 'n1_accept'), 'daemon_close_rows.py': ('cl1', 'cl2', 'cl3'), 'mcp_stdio.py': ('start',),
             'fixture.py': ('stage', 'delegate_windows'), 'w1_windows.py': ('run',), 'wsl-owned.py': ('main',), 'driver.py': ('main',),
             'g1_live_member.py': ('main',), 'g2_probe_timing.py': ('main',)}
    PURE = {'ArgumentParser', 'add_argument', 'parse_args', 'error', 'print', 'dumps', 'fingerprint', 'parse', 'gates', 'verify_source',
            'chdir', 'probe_script', 'Path', 'resolve', 'is_relative_to', 'evidence_root'}

    def test_lock_before_any_host_call(self):
        for name, functions in self.ENTRY.items():
            tree = ast.parse((BASE / name).read_text())
            for function in functions:
                defs = [f for f in ast.walk(tree) if isinstance(f, ast.FunctionDef) and f.name == function]
                self.assertTrue(defs, name + ':' + function)
                for node in defs:
                    calls = sorted((c for c in ast.walk(node) if isinstance(c, ast.Call)), key=lambda c: (c.lineno, c.col_offset))
                    names = [validate.callee(c) for c in calls]
                    self.assertIn('require_lock', names, name + ':' + function)
                    before = names[:names.index('require_lock')]
                    self.assertTrue(set(before) <= self.PURE, '%s:%s calls %s before the lock' % (name, function, set(before) - self.PURE))


class Attribution(unittest.TestCase):
    VSOCK = 'UtilAcceptVsock:273: accept4 failed 110\n'
    TOOL_TIMEOUT = {'step': 'doctor:tool.claude', 'reason': 'x', 'shellInit': 'doctor-tool', 'message': '확인하지 못함: 2초 시한을 초과했습니다', 'timeout': True}

    def env_failure(self):
        error, _ = test_s7_daemon.WslDaemon.setup_with(test_s7_daemon.WslDaemon(), {'steps': [{'id': 'env', 'ok': False, 'message': 'bash timed out'}]}, code=1)
        return error.failure

    def test_broken_interop_turns_stalls_into_not_run(self):
        for failure in (evidence.failure('setup', 'boom', stderr=self.VSOCK), evidence.failure('runtime.start', 'boom', journal=['x', self.VSOCK]),
                        self.env_failure(), self.TOOL_TIMEOUT):
            m = matrix(interopBroken=True)
            evidence.record(m, 'CS3', 'FAIL', [], 'boom', failure=failure)
            row = m['cases']['CS3']
            self.assertEqual((row['status'], row['reason']), ('NOT_RUN', evidence.reason('R-IOP-STALL')), failure['step'])
            self.assertEqual(row['originalFailure']['status'], 'FAIL')
            self.assertNotIn('UtilAcceptVsock:273', json.dumps(row))  # counts only
            m = matrix(interopBroken=False)
            evidence.record(m, 'CS3', 'FAIL', [], 'boom', failure=failure)
            self.assertEqual(m['cases']['CS3']['status'], 'FAIL')

    def test_other_failures_stay_fail(self):
        for failure in (dict(self.TOOL_TIMEOUT, message='없음: 실행 파일을 찾지 못했습니다', timeout=False), evidence.failure('setup', 'boom', timeout=True),
                        {'step': 'setup:units', 'shellInit': None, 'message': 'denied'}, None):
            for broken in (True, False):
                m = matrix(interopBroken=broken)
                evidence.record(m, 'CS3', 'FAIL', [], 'boom', failure=failure)
                self.assertEqual(m['cases']['CS3']['status'], 'FAIL', repr(failure))

    def test_conclude_offers_only_a_sole_doctor_part(self):
        finished = []
        live = Fake(data={}, put=lambda case, key, value: live.data.setdefault(case, {}).__setitem__(key, value),
                    finish=lambda case, status, reason=None, partial=None, failure=None, **k: finished.append((status, failure)))
        live.data['H1'] = {'failure': dict(self.TOOL_TIMEOUT)}
        agents_live.conclude(live, 'H1', {'a': True, 'b': True, 'c': True, 'd': False}, [])
        self.assertEqual(finished[-1][1]['shellInit'], 'doctor-tool')
        live.data['H1'] = {'failure': dict(self.TOOL_TIMEOUT)}
        agents_live.conclude(live, 'H1', {'a': False, 'b': True, 'c': True, 'd': False}, [])
        self.assertIsNone(finished[-1][1].get('shellInit'))

    def test_driver_groups(self):
        m = matrix(interopBroken=True)
        with tempfile.TemporaryDirectory() as tmp:
            stub = Fake(cases=evidence.FLOWS['wsl-fresh'], matrix=m, evidence=Path(tmp), journal_since=lambda t0: [])
            stub.pending = lambda case: driver.Session.pending(stub, case)
            stub.case_result = lambda case, status, files, reason=None, partial=None, failure=None, **d: evidence.record(
                m, case, status, files, reason, failure=failure, partial=partial, **d)
            (Path(tmp) / 'cases').mkdir()

            def raise_(error):
                def run(selected):
                    raise error
                return run
            driver.Session.guarded(stub, ['CL1', 'CL2'], raise_(RuntimeError('boom')))
            self.assertEqual((m['cases']['CL1']['status'], m['cases']['CL2']['status']), ('FAIL', 'NOT_RUN'))
            self.assertIn('Not reached', m['cases']['CL2']['reason'])
            original = (stub.evidence / 'cases/CL1-error.json').read_bytes()
            driver.Session.guarded(stub, ['CL1', 'CS4'], raise_(RuntimeError('later row')))
            self.assertTrue((stub.evidence / 'cases/CS4-error.json').is_file())
            self.assertEqual((stub.evidence / 'cases/CL1-error.json').read_bytes(), original)
            env = wsl_daemon.StepFailed('setup step env failed', self.env_failure(), {'steps': []})
            driver.Session.guarded(stub, ['CS3'], raise_(env))
            self.assertEqual(m['cases']['CS3']['reason'], evidence.reason('R-IOP-STALL'))
            self.assertTrue((Path(tmp) / 'cases/CS3-step.json').is_file())
            driver.Session.guarded(stub, ['SV1'], raise_(agents_live.StopPrompt('update')))
            self.assertTrue(m['cases']['SV1']['reason'].startswith(evidence.reason('R-PROMPT')))
            driver.Session.guarded(stub, ['NT1', 'CL3'], raise_(agents_live.Refused('guard')))
            self.assertTrue(all(m['cases'][c]['reason'].startswith('Harness guard refused') for c in ('NT1', 'CL3')))
            driver.Session.guarded(stub, ['CL1'], raise_(evidence.Unavailable('x')))
            self.assertEqual(m['cases']['CL1']['status'], 'FAIL')  # a recorded FAIL is never overwritten


class Answers(unittest.TestCase):
    def test_answers_file(self):
        # M2: the controller owns the values (Ruling 79 set Q5 true); the file must parse, every answer is a bool, and it is the user's.
        # 1.0.1 (D6): answers.json is run state. It exists only in the run copy, so the repository copy checks a sample.
        path = BASE / 'answers.json'
        value = evidence.parse_answers(path.read_bytes() if path.is_file() else json.dumps(answers()))
        self.assertTrue(all(type(value[q]) is bool for q in evidence.ANSWER_KEYS))
        self.assertIs(type(value['interopBroken']), bool)
        self.assertEqual((value['source'], value['recordedBy']), ('user', 'controller'))
        for bad in (dict(answers(), Q1='yes'), dict(answers(), extra=1), dict(answers(), source='agent'), dict(answers(), recordedBy='harness'),
                    dict(answers(), recordedAt='today'), {k: v for k, v in answers().items() if k != 'Q5'}, dict(answers(), notes={'Q9': 'x'})):
            with self.assertRaises(ValueError):
                evidence.parse_answers(json.dumps(bad))

    def test_pass_needs_the_answer_and_the_gates(self):
        m = matrix()
        m['gates'].update(installer={'status': 'PASS'}, wsl_identity={'status': 'PASS'}, trust_answer={'status': 'PASS'})
        with self.assertRaises(ValueError):
            evidence.record(m, 'H1', 'PASS', ['x'], surface='wsl-artifact')  # Q1 false
        with self.assertRaises(ValueError):
            evidence.record(m, 'CS3', 'PASS', ['x'], surface='installed-native')  # a WSL flow records wsl-artifact
        evidence.record(m, 'CS3', 'PASS', ['x'], surface='wsl-artifact')
        m = matrix(Q1=True)
        with self.assertRaises(ValueError):
            evidence.record(m, 'H1', 'PASS', ['x'], surface='wsl-artifact')  # gates missing
        m = matrix('fresh')
        m['gates'].update(installer={'status': 'PASS'})
        with self.assertRaises(ValueError):
            evidence.record(m, 'A1', 'PASS', ['x'], surface='wsl-artifact')
        evidence.record(m, 'A1', 'FAIL', ['x'], 'boom')
        evidence.record(m, 'A1', 'PASS', ['x'], surface='installed-native')
        self.assertEqual(m['cases']['A1']['status'], 'FAIL')
        stub = Fake(flow_name='wsl-fresh', matrix=matrix(), save=lambda: None)
        driver.Session.case_result(stub, 'H1', 'PASS', ['x'], surface='wsl-artifact')  # a refused PASS records NOT_RUN, never PASS
        self.assertEqual(stub.matrix['cases']['H1']['status'], 'NOT_RUN')
        self.assertIn('Evidence gate refused', stub.matrix['cases']['H1']['reason'])

    def test_partial_display(self):
        m = matrix()
        evidence.record(m, 'C1', 'NOT_RUN', ['x'], evidence.reason('R-IOP½'), partial=['a', 'b', 'c'])
        self.assertEqual(m['cases']['C1']['display'], 'NOT_RUN(부분: a, b, c)')
