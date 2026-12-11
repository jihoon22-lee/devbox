from pathlib import Path
from unittest.mock import patch
import agents_live
import common
import hashlib
import json
import mcp_stdio
import os
import re
import subprocess
import tempfile
import unittest
import validate
import wsl_daemon
from test_s7_support import BASELINE_SHA, NONCE, NO_LOCK, WORKTREE, answers, candidate_sha, wsl_owned


class WslDaemon(unittest.TestCase):
    @unittest.skipUnless(Path(WORKTREE).is_dir(), 'worktree absent')
    def test_scripts_at_both_bound_shas(self):
        for sha in (candidate_sha(), BASELINE_SHA):
            source = common.git(WORKTREE, 'show', sha + ':' + wsl_daemon.DEPLOY_CORE)
            out = wsl_daemon.scripts(WORKTREE, sha, hashlib.sha256(source).hexdigest())
            found = wsl_daemon.extract(source)
            paths = found['paths'].replace('@STORAGE@', 'devbox-accept')
            self.assertEqual(out['install'], paths + '\n' + found['install'])
            self.assertEqual(out['exec'], paths + '\nexec "$d/devbox" "$@"')
            text = source.decode()
            self.assertIn('format!("{paths}\\n{INSTALL_SCRIPT}")', text)
            self.assertIn('format!("{paths}\\nexec \\"$d/devbox\\" \\"$@\\"")', text)
            with self.assertRaises(ValueError):
                wsl_daemon.scripts(WORKTREE, sha, '0' * 64)

    def test_extract_needs_exactly_one_of_each(self):
        one = 'const PATHS_SCRIPT: &str = r#"p"#;\nconst INSTALL_SCRIPT: &str = r#"i"#;\n'
        self.assertEqual(wsl_daemon.extract(one), {'paths': 'p', 'install': 'i'})
        for bad in ('const PATHS_SCRIPT: &str = r#"p"#;\n', one + 'const INSTALL_SCRIPT: &str = r#"j"#;\n'):
            with self.assertRaises(ValueError):
                wsl_daemon.extract(bad)
        self.assertEqual(wsl_daemon.compose({'paths': 'X=@STORAGE@', 'install': 'I'}),
                         {'install': 'X=devbox-accept\nI', 'exec': 'X=devbox-accept\nexec "$d/devbox" "$@"'})

    @unittest.skipUnless(Path(WORKTREE).is_dir(), 'worktree absent')
    def test_argv_literals_in_each_sha(self):
        show = lambda sha, name: common.git(WORKTREE, 'show', sha + ':' + name).decode()
        shas = {'candidate': candidate_sha(), 'baseline': BASELINE_SHA}
        sources = {side: show(sha, wsl_daemon.DEPLOY_CORE) + '\n' + show(sha, wsl_daemon.DEPLOY_PLATFORM) for side, sha in shas.items()}
        rows = [(side, argv) for (side, _), argv in wsl_daemon.SETUP_ARGV.items()]
        rows += [(side, wsl_daemon.scripts(WORKTREE, sha)['doctorArgv']) for side, sha in shas.items()]
        self.assertEqual(len(rows), 5)
        for side, argv in rows:
            self.assertTrue(wsl_daemon.argv_in_source(argv, sources[side]), (side, argv))
        self.assertTrue(wsl_daemon.argv_in_source(['setup', '--json', '--restart'], show(shas['candidate'], wsl_daemon.DEPLOY_CORE)))
        self.assertFalse(wsl_daemon.argv_in_source(['doctor', '--json', '--startup'], sources['baseline']))  # rc.1 has no --startup
        self.assertFalse(wsl_daemon.argv_in_source(['doctor', '--json', '--verbose'], sources['candidate']))
        for sha in shas.values():  # platform/deploy.rs: install 120 s, setup 90 s, doctor 30 s at both SHAs
            platform = show(sha, wsl_daemon.DEPLOY_PLATFORM)
            if 'setup_and_doctor_script' in platform:
                self.assertIn('process::run(cmd, vec![], Duration::from_secs(120)', platform)
                self.assertEqual(wsl_daemon.TIMEOUTS['setup'] + wsl_daemon.TIMEOUTS['doctor'], 120)
                continue
            for step in ('install', 'setup', 'doctor'):
                self.assertIn('Duration::from_secs(%d)' % wsl_daemon.TIMEOUTS[step], platform, (sha, step))

    def test_environments(self):
        self.assertEqual(set(wsl_daemon.ENV_INSTALL), set(wsl_daemon.ENV_INSTALL_KEYS))
        self.assertEqual(set(wsl_daemon.ENV_SETUP), set(wsl_daemon.ENV_SETUP_KEYS))
        self.assertEqual(wsl_daemon.ENV_INSTALL['PATH'], '/usr/bin:/bin')
        self.assertEqual((wsl_daemon.ENV_SETUP['PATH'], wsl_daemon.ENV_SETUP['LANG']), ('/usr/local/bin:/usr/bin:/bin', 'C.UTF-8'))
        self.assertEqual(wsl_daemon.exec_argv({'exec': 'E'}, ['setup', '--json']), ['env', 'DEVBOX_INSTANCE=accept', 'sh', '-c', 'E', 'sh', 'setup', '--json'])

    def test_imports_nothing_native(self):
        self.assertEqual(validate.scan_wsl_modules(validate.helpers()), [])

    def test_flagged(self):
        for argv in (['bash', '-ic', 'x'], ['/bin/bash', '-i', '-c', 'x'], ['bash', '-lic', 'x'], ['bash', '-o', 'pipefail', '-i', '-c', 'x'],
                     ['claude', '--version'], ['/usr/bin/codex', '--version'], ['node', '/x/opencode', '--version']):
            self.assertIsNotNone(wsl_daemon.flagged(argv), argv)
        for argv in (['bash', '-lc', 'env -0'], ['bash', 'script.sh', '-i', '-c'], ['opencode', 'run'], ['sh', '-c', 'x'], []):
            self.assertIsNone(wsl_daemon.flagged(argv), argv)

    def test_install_refusal_and_setup_report(self):
        with tempfile.TemporaryDirectory() as tmp:
            data = Path(tmp) / 'devbox-linux'
            data.write_bytes(b'bin')
            m = {'linuxArtifacts': {'candidate': {'path': str(data), 'sha256': hashlib.sha256(b'bin').hexdigest()}}, 'acceptBinary': '/x'}
            calls = []

            def run(argv, input=None, env=None, capture_output=True, timeout=None):
                calls.append((argv, input, env, timeout))
                return subprocess.CompletedProcess(argv, 63, b'', b'refused')
            with patch.object(wsl_daemon, 'require_lock', NO_LOCK):
                with self.assertRaisesRegex(RuntimeError, 'refused'):
                    wsl_daemon.install_binary(m, 'candidate', {'install': 'I', 'sha256': {'install': 'h'}}, run=run, home=Path(tmp))
            self.assertEqual(calls[0][0], ['sh', '-c', 'I', 'sh', m['linuxArtifacts']['candidate']['sha256']])
            self.assertEqual((calls[0][1], calls[0][2], calls[0][3]), (b'bin', {'HOME': tmp, 'PATH': '/usr/bin:/bin'}, 120))
            data.write_bytes(b'other')
            with patch.object(wsl_daemon, 'require_lock', NO_LOCK), self.assertRaises(ValueError):
                wsl_daemon.install_binary(m, 'candidate', {'install': 'I', 'sha256': {'install': 'h'}}, run=run, home=Path(tmp))

    def setup_with(self, stdout, code=0, raises=None):
        seen = {}

        def run(argv, env=None, capture_output=True, timeout=None):
            seen.update(argv=argv, env=env, timeout=timeout)
            if raises:
                raise raises
            return subprocess.CompletedProcess(argv, code, json.dumps(stdout).encode(), b'')
        with patch.object(wsl_daemon, 'require_lock', NO_LOCK), patch.object(wsl_daemon, 'env_summary', lambda m: {'present': False}):
            try:
                return wsl_daemon.setup({}, 'candidate', 'redeploy', {'exec': 'E'}, run=run), seen
            except wsl_daemon.StepFailed as error:
                return error, seen

    def test_setup_parses_steps_and_marks_env_failures(self):
        ok, seen = self.setup_with({'steps': [{'id': 'env', 'ok': True, 'message': 'ok'}, {'id': 'restart', 'ok': True, 'message': '재시작'}]})
        self.assertEqual((ok['status'], ok['restartMessage'], seen['timeout']), ('PASS', '재시작', 90))
        self.assertEqual(seen['argv'][-3:], ['setup', '--json', '--restart'])
        self.assertEqual(seen['env'], wsl_daemon.env_setup())
        env_fail, _ = self.setup_with({'steps': [{'id': 'env', 'ok': False, 'message': 'bash timed out'}]}, code=1)
        self.assertIsInstance(env_fail, wsl_daemon.StepFailed)
        self.assertEqual((env_fail.failure['step'], env_fail.failure['shellInit']), ('setup:env', 'setup-env'))
        other, _ = self.setup_with({'steps': [{'id': 'units', 'ok': False, 'message': 'denied'}]}, code=1)
        self.assertIsNone(other.failure['shellInit'])
        timeout, _ = self.setup_with(None, raises=subprocess.TimeoutExpired(['x'], 90))
        self.assertEqual((timeout.failure['step'], timeout.failure['timeout']), ('setup', True))

    def test_startup_doctor_rows(self):
        report = {'checks': [{'id': 'tool.claude', 'status': 'warn', 'message': 'x' * 500}, {'id': 'os.wslconfig', 'status': 'ok', 'message': 'secret'}]}
        run = lambda argv, env=None, capture_output=True, timeout=None: subprocess.CompletedProcess(argv, 0, json.dumps(report).encode(), b'')
        with patch.object(wsl_daemon, 'require_lock', NO_LOCK):
            row = wsl_daemon.startup_doctor({}, 'baseline', {'exec': 'E', 'doctorArgv': ['doctor', '--json']}, run=run)
        self.assertEqual(row['argv'], ['doctor', '--json'])
        self.assertEqual(row['checks'], [{'id': 'tool.claude', 'status': 'warn', 'message': 'x' * 200}, {'id': 'os.wslconfig', 'status': 'ok'}])

    def test_drvfs_absent(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(wsl_daemon, 'WINDOWS_LOCAL', re.compile(re.escape(tmp))):
            (Path(tmp) / 'DevboxAccept-other').mkdir()
            self.assertEqual(wsl_daemon.drvfs_absent(tmp)['otherAcceptNames'], ['DevboxAccept-other'])
            for name in ('DevboxAccept-s7-ab', 'DevboxAccept-s' + '6-cd'):
                (Path(tmp) / name).mkdir()
                with self.assertRaises(RuntimeError):
                    wsl_daemon.drvfs_absent(tmp)
                (Path(tmp) / name).rmdir()
        with self.assertRaises(ValueError):
            wsl_daemon.drvfs_absent('/tmp')


class OwnedRpc(unittest.TestCase):
    RUN = 'ab' * 16

    def m(self, **extra):
        paths = {name: '/f/' + name for name in ('P-TOOLS', 'P-CL', 'P-SUB', 'sub-src', 'P-SV')}
        ids = {name: 'id-' + name.lower() for name in ('P-TOOLS', 'P-CL', 'P-SUB', 'P-SV')}
        m = {'nonce': NONCE, 'projectPaths': paths, 'projectIdByName': ids, 'projectIds': list(ids.values()), 'agentIds': ['a1', 'a2', 'a3'],
             'clAgentIds': ['a2', 'a3'], 'runIds': [self.RUN], 'terminalIds': ['t1'], 'answers': answers(), 'a4ServiceId': None,
             'lastPreview': {'id-p-sv': {'expectedCanonicalPath': '/f/P-SV', 'expectedDigest': 'd', 'expectedScopeVersion': 3}},
             'lastDiscardCheck': {'a1': {'headOid': 'h1', 'unmergedCommits': 0, 'fingerprint': None}},
             'lastChanges': {'a2': {'headOid': 'h2', 'baseOid': 'b2'}},
             'lastCandidates': {'id-p-cl': {'worktrees': ['/f/P-CL-agents/x'], 'branches': ['s7-%s-2' % NONCE], 'offBase': [], 'submodules': []},
                                'id-p-sub': {'worktrees': [], 'branches': [], 'offBase': [], 'submodules': ['/f/P-SUB-agents/y']}},
             'agents': {'a3': {'worktreePath': '/f/P-SUB-agents/y', 'branch': 's7-%s-3' % NONCE}}, 'trustObservation': {}}
        m.update(extra)
        return m

    def create(self, **extra):
        params = {'projectId': 'id-p-tools', 'title': 's7-opencode-1', 'profile': 'opencode', 'worktree': True,
                  'prompt': agents_live.text_for(NONCE, 'P-OK'), 'branch': 's7-%s-1' % NONCE}
        params.update(extra)
        return params

    def test_owned_values_are_accepted(self):
        m = self.m()
        ok = [('system.info', {}), ('system.doctor', {}), ('projects.list', {}), ('agents.list', {}), ('agents.list', {'includeClosedHours': 24}),
              ('agents.get', {'id': 'a1'}), ('agents.usage', {'id': 'a1'}), ('agents.discard_check', {'id': 'a1'}), ('agents.changes', {'id': 'a2'}),
              ('agents.cleanup_candidates', {'projectId': 'id-p-cl'}), ('runtime.get', {'runId': self.RUN}),
              ('runtime.runs', {'projectId': 'id-p-sv', 'limit': 10}),
              ('logs.search', {'sources': [{'kind': 'run', 'runId': self.RUN}], 'query': '한글 s7', 'regex': False, 'limit': 10}),
              ('search.notes', {'text': 's7-nt1-' + NONCE, 'limit': 10}), ('projects.add', {'path': '/f/P-SV'}),
              ('projects.trust_preview', {'id': 'id-p-sv', 'operation': 'run', 'agentId': None, 'worktrees': [], 'worktree': None}),
              ('projects.trust_approve', {'id': 'id-p-sv', 'expectedCanonicalPath': '/f/P-SV', 'expectedDigest': 'd', 'expectedScopeVersion': 3}),
              ('runtime.start', {'projectId': 'id-p-sv', 'id': 's7sv1'}), ('runtime.stop', {'runId': self.RUN}), ('agents.create', self.create()),
              ('agents.create', self.create(profile='claude', title='s7-claude-1')),  # the one trust-observation task in P-TOOLS
              ('agents.send', {'id': 'a1', 'text': agents_live.text_for(NONCE, 'T-ZW1')}), ('agents.resume', {'id': 'a1'}),
              ('agents.review', {'id': 'a2'}), ('agents.merge', {'id': 'a2', 'strategy': 'squash', 'message': None, 'expect': {'headOid': 'h2', 'baseOid': 'b2'}}),
              ('agents.discard', {'id': 'a1', 'expect': {'headOid': 'h1', 'unmergedCommits': 0}}),
              ('agents.cleanup', {'projectId': 'id-p-cl', 'worktrees': ['/f/P-CL-agents/x'], 'branches': ['s7-%s-2' % NONCE]}),
              ('agents.cleanup', {'projectId': 'id-p-sub', 'worktrees': ['/f/P-SUB-agents/y'], 'branches': ['s7-%s-3' % NONCE]}),
              ('terminal.create', {'projectId': 'id-p-sub', 'cwd': '/f/P-SUB', 'title': 's7-cl3'}), ('terminal.close', {'id': 't1'})]
        for method, params in ok:
            wsl_owned.authorize(m, method, params)
        self.assertEqual({method for method, _ in ok}, wsl_owned.READ_ONLY | wsl_owned.OWNED_MUTATIONS)

    def test_foreign_or_extra_values_are_refused(self):
        m = self.m()
        bad = [('agents.get', {'id': 'foreign'}), ('agents.get', {'id': 'a1', 'x': 1}), ('agents.changes', {'id': 'a1'}), ('runtime.get', {'runId': 'cd' * 16}),
               ('runtime.runs', {'projectId': 'foreign'}), ('runtime.runs', {'projectId': 'id-p-sv', 'limit': 101}), ('agents.list', {'includeClosedHours': 169}),
               ('logs.search', {'sources': [{'kind': 'run', 'runId': self.RUN}], 'query': 'x', 'regex': True, 'limit': 10}),
               ('logs.search', {'sources': [{'kind': 'run', 'runId': self.RUN}], 'query': 'x', 'regex': False, 'limit': 10, 'before': 1}),
               ('search.notes', {'text': 'other', 'limit': 10}), ('projects.add', {'path': '/home/u/real'}),
               ('projects.trust_preview', {'id': 'id-p-sv', 'operation': 'everything'}),
               ('projects.trust_preview', {'id': 'id-p-sv', 'operation': 'run'}),  # the old two-key shape (trust_context_invalid in run 1)
               ('projects.trust_approve', {'id': 'id-p-sv', 'expectedCanonicalPath': '/f/P-SV', 'expectedDigest': 'stale', 'expectedScopeVersion': 3}),
               ('runtime.start', {'projectId': 'id-p-sv', 'id': 'web'}), ('runtime.start', {'projectId': 'id-p-sv', 'id': 's7sv1', 'worktree': 'x'}),
               ('agents.create', self.create(profile='bash')), ('agents.create', self.create(prompt='rm -rf /')),
               ('agents.create', self.create(branch='agent/s7-x')), ('agents.create', self.create(baseBranch='main')),
               ('agents.create', self.create(projectId='id-p-cl', profile='claude')),  # claude beyond P-TOOLS without Q1
               ('agents.send', {'id': 'a1', 'text': 'free text'}), ('agents.send', {'id': 'foreign', 'text': 'exit'}),
               ('agents.merge', {'id': 'a2', 'strategy': 'squash', 'message': None, 'expect': {'headOid': 'old', 'baseOid': 'b2'}}),
               ('agents.merge', {'id': 'a1', 'strategy': 'squash', 'message': None, 'expect': {'headOid': 'h2', 'baseOid': 'b2'}}),
               ('agents.discard', {'id': 'a1', 'expect': {'headOid': 'stale', 'unmergedCommits': 0}}),
               ('agents.cleanup', {'projectId': 'id-p-cl', 'worktrees': ['/f/P-CL-agents/other'], 'branches': []}),
               ('agents.cleanup', {'projectId': 'id-p-cl', 'worktrees': [], 'branches': ['main']}),
               ('agents.cleanup', {'projectId': 'id-p-sub', 'worktrees': [], 'branches': ['s7-%s-3' % NONCE]}),  # held branch without its folder
               ('agents.cleanup', {'projectId': 'id-p-sv', 'worktrees': [], 'branches': []}),
               ('terminal.create', {'projectId': 'id-p-sub', 'cwd': '/f/P-CL', 'title': 's7-cl3'}),
               ('terminal.create', {'projectId': 'id-p-sub', 'cwd': '/f/P-SUB', 'title': 's7-cl3', 'command': 'bash'}),
               ('terminal.close', {'id': 'foreign'}), ('tools.support_bundle', {}), ('secrets.set', {}), ('projects.remove', {'id': 'id-p-sv'})]
        for method, params in bad:
            with self.assertRaises(ValueError, msg=method + repr(params)):
                wsl_owned.authorize(m, method, params)
        observed = self.m(trustObservation={'claude': 'a1'})
        with self.assertRaises(ValueError):
            wsl_owned.authorize(observed, 'agents.create', self.create(profile='claude', title='s7-claude-2'))
        wsl_owned.authorize(self.m(answers=answers(Q1=True), trustObservation={'claude': 'a1'}), 'agents.create',
                            self.create(projectId='id-p-cl', profile='claude'))

    def test_replies_are_recorded(self):
        m = self.m(agentIds=[], clAgentIds=[], agents={}, runIds=[], agentWorktrees=[])
        wsl_owned.record_reply(m, 'agents.create', self.create(projectId='id-p-cl', profile='claude'),
                               {'id': 'n1', 'projectId': 'id-p-cl', 'terminalId': 't9', 'worktreePath': '/f/P-CL-agents/n1', 'branch': 'b'})
        self.assertEqual((m['agentIds'], m['clAgentIds'], m['trustObservation'], m['agentWorktrees']), (['n1'], ['n1'], {'claude': 'n1'}, ['/f/P-CL-agents/n1']))
        self.assertEqual(m['agents']['n1']['terminalIds'], ['t9'])
        with self.assertRaises(ValueError):
            wsl_owned.record_reply(m, 'agents.create', self.create(), {'id': 'n2', 'projectId': 'other'})
        foreign = 'cd' * 16
        wsl_owned.record_reply(m, 'runtime.runs', {'projectId': 'id-p-sv'}, {'items': [
            {'id': self.RUN, 'projectId': 'id-p-sv', 'unit': 'devbox-accept-run-' + self.RUN + '.service'},
            {'id': foreign, 'projectId': 'other', 'unit': 'devbox-accept-run-' + foreign + '.service'},
            {'id': '../x', 'projectId': 'id-p-sv', 'unit': 'devbox-accept-run-../x.service'}]})
        self.assertEqual(m['runIds'], [self.RUN])
        wsl_owned.record_reply(m, 'agents.cleanup_candidates', {'projectId': 'id-p-sub'}, {'worktrees': [], 'branches': [], 'submodules': ['/f/s']})
        self.assertEqual(m['lastCandidates']['id-p-sub']['submodules'], ['/f/s'])

    def test_trust_preview_context_is_checked(self):
        """Fix round 1 item 5: the app's five keys, and a context that names only owned, recorded objects."""
        m = self.m(agents={'a2': {'projectId': 'id-p-cl', 'worktreePath': '/f/P-CL-agents/x'}, 'a1': {'projectId': 'id-p-tools'}})
        ok = [common.trust_context('id-p-tools', 'create', worktree=True), common.trust_context('id-p-sv', 'run'),
              common.trust_context('id-p-cl', 'discard', agent_id='a2'), common.trust_context('id-p-cl', 'merge', agent_id='a2'),
              common.trust_context('id-p-tools', 'discard', agent_id='a1'),
              common.trust_context('id-p-cl', 'cleanup', worktrees=['/f/P-CL-agents/x'])]
        for params in ok:
            wsl_owned.authorize(m, 'projects.trust_preview', params)
        base = common.trust_context('id-p-cl', 'discard', agent_id='a2')
        bad = [{'id': 'id-p-cl', 'operation': 'discard'}, dict(base, agentId='foreign'), dict(base, agentId='a1'),  # a1 is in another project
               dict(base, worktrees=['/f/P-CL-agents/x']), dict(base, worktree=True), dict(base, extra=1),
               dict(common.trust_context('id-p-tools', 'create', worktree=True), worktree=False),
               dict(common.trust_context('id-p-tools', 'create', worktree=True), worktree=None),
               dict(common.trust_context('id-p-sv', 'run'), agentId='a2'),
               dict(common.trust_context('id-p-cl', 'cleanup', worktrees=['/f/P-CL-agents/x']), worktrees=['/f/P-CL-agents/other']),
               dict(common.trust_context('id-p-cl', 'cleanup', worktrees=['/f/P-CL-agents/x']), worktrees=[]),
               dict(common.trust_context('id-p-sub', 'run'), operation='cleanup', worktrees=['/f/P-SUB-agents/y']),  # held, not a worktree candidate
               dict(common.trust_context('id-p-sv', 'run'), operation='launch'), dict(base, operation='test'), dict(base, operation='pr'),
               dict(common.trust_context('foreign', 'run'))]
        for params in bad:
            with self.assertRaises(ValueError, msg=repr(params)):
                wsl_owned.authorize(m, 'projects.trust_preview', params)

    def test_trust_observation_pending_before_create(self):
        """M9: the observation is on disk before agents.create, so a lost reply cannot buy a second trust task."""
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / 'ownership.json'
            common.dump(path, self.m(agentIds=[], agents={}))
            seen = []

            def lost(m, method, params):
                seen.append(json.loads(path.read_text()).get('trustObservation'))
                raise TimeoutError('RPC whole-request deadline')
            with patch.object(wsl_owned, 'load_owned', lambda p: (Path(p), json.loads(Path(p).read_text()))):
                with self.assertRaises(TimeoutError):
                    wsl_owned.rpc_owned(path, 'agents.create', self.create(profile='claude', title='s7-claude-1'), call=lost)
                self.assertEqual(seen, [{'claude': wsl_owned.PENDING}])
                with self.assertRaises(ValueError):  # the backstop refuses the second trust-observation create
                    wsl_owned.rpc_owned(path, 'agents.create', self.create(profile='claude', title='s7-claude-2'),
                                        call=lambda *a: self.fail('called'))
                common.dump(path, self.m(agentIds=[], agents={}))
                reply = {'id': 'n1', 'projectId': 'id-p-tools', 'terminalId': 't9'}
                wsl_owned.rpc_owned(path, 'agents.create', self.create(profile='claude', title='s7-claude-1'), call=lambda *a: reply)
                self.assertEqual(json.loads(path.read_text())['trustObservation'], {'claude': 'n1'})
                # an opencode create writes nothing
                wsl_owned.rpc_owned(path, 'agents.create', self.create(), call=lambda *a: dict(reply, id='n2'))
                self.assertEqual(json.loads(path.read_text())['trustObservation'], {'claude': 'n1'})


class Mcp(unittest.TestCase):
    def test_tool_names_and_texts(self):
        m = {'agentIds': ['a1'], 'nonce': NONCE}
        mcp_stdio.authorize_call(m, 'devbox_agents', {})
        mcp_stdio.authorize_call(m, 'devbox_agent_send', {'id': 'a1', 'text': agents_live.text_for(NONCE, 'T-FF')})
        for name, arguments in [('devbox_agents', {'x': 1}), ('devbox_agent_send', {'id': 'other', 'text': 'exit'}),
                                ('devbox_agent_send', {'id': 'a1', 'text': 'anything'}), ('devbox_agent_send', {'id': 'a1', 'text': 'exit', 'x': 1}),
                                ('devbox_agent_stop', {'id': 'a1'}), ('devbox_run', {})]:
            with self.assertRaises(ValueError, msg=name):
                mcp_stdio.authorize_call(m, name, arguments)
        self.assertEqual(mcp_stdio.TOOLS, ('devbox_agents', 'devbox_agent_send'))
        self.assertEqual(mcp_stdio.argv_for('/b/devbox')[1:], ['--instance', 'accept', 'mcp'])
        self.assertEqual(set(mcp_stdio.environment('/h')), {'HOME', 'PATH', 'XDG_RUNTIME_DIR'})

    def test_rc1_binary_must_hash_to_the_baseline_receipt(self):
        with tempfile.TemporaryDirectory() as tmp:
            directory = Path(tmp) / '.local/share/devbox-accept/bin'
            directory.mkdir(parents=True)
            data = b'rc1 binary'
            sha = hashlib.sha256(data).hexdigest()
            target = directory / ('devbox-' + sha)
            target.write_bytes(data)
            target.chmod(0o700)
            fd, path = mcp_stdio.open_baseline(tmp, sha)
            os.close(fd)
            self.assertEqual(path, str(target))
            target.write_bytes(b'changed')
            with self.assertRaises(ValueError):
                mcp_stdio.open_baseline(tmp, sha)
            with self.assertRaises(FileNotFoundError):
                mcp_stdio.open_baseline(tmp, '0' * 64)
