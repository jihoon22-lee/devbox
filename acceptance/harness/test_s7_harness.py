import driver_support
import driver_windows
"""S7-14 pure tests (changes §12): injected fakes and temporary folders only.

Nothing here starts a tool, tmux, systemctl, devbox, gh, PowerShell or a Windows program. Every Live and
trust_probe gets a fake HOME, so ~/.claude.json and ~/.codex/config.toml are never opened. Worktree reads
are `git show` only. The live-artifact test runs only with S7_LIVE_ARTIFACTS=1 and the controller's
<common>/devbox-verification/s7/test-binding.json.
"""
from pathlib import Path
from unittest.mock import patch
import common
import copy
import driver
import evidence
import fixture
import hashlib
import json
import os
import tempfile
import unittest
import validate
import w1_windows
from test_s7_support import BASE, B_SHA, C_SHA, Fake, LOCAL, NO_LOCK, answers, fake_common_dir, make_artifacts, wsl_owned


class Literals(unittest.TestCase):
    S6 = ('19cff21e', '40305797593', 'v1/s6-release', 'v1-s6-release', 'devbox-s6-accept', 'DevboxAccept-s6', '.s6-accept-owner',
          '90-s6-owned', 's6-accept-fixture', 's6-vault', 'S6Identity', 'S6ExactStop', 'S6G1', 'S6A4')
    CANDIDATE = ('240430cc', '22731033', '40d97a83')

    def files(self):
        return [p for p in sorted(BASE.iterdir()) if p.is_file() and (p.suffix in {'.py', '.ps1'} or p.name in ('matrix-text.json', 'README.md', 'README-flows.md'))
                and not p.name.startswith('test_')]

    def test_no_s6_literal(self):
        for path in self.files():
            text = path.read_text(encoding='utf-8-sig')
            for needle in self.S6:
                self.assertNotIn(needle, text, '%s holds %s' % (path.name, needle))

    def test_no_candidate_literal(self):
        for path in self.files():
            text = path.read_text(encoding='utf-8-sig')
            for needle in self.CANDIDATE:
                self.assertNotIn(needle, text, '%s holds %s' % (path.name, needle))

    def test_no_scratch_path_in_helpers(self):
        for name, text in validate.helpers().items():
            self.assertNotIn(validate.SCRATCH, text, name)


class Provenance(unittest.TestCase):
    def run_record(self, sha=C_SHA, run=17, branch=evidence.BRANCHES['candidate']):
        return {'repository': {'full_name': evidence.REPO}, 'head_repository': {'full_name': evidence.REPO}, 'head_branch': branch,
                'path': evidence.WORKFLOW, 'head_sha': sha, 'status': 'completed', 'conclusion': 'success', 'event': 'workflow_dispatch', 'id': run}

    def test_branches(self):
        evidence.verify_run(self.run_record(), C_SHA, 17, evidence.BRANCHES['candidate'])
        evidence.verify_run(self.run_record(branch='v1/s7-rc1-accept'), C_SHA, 17, evidence.BRANCHES['baseline'])
        refused = [('head_branch', 'v1/s7-rc1-accept'), ('conclusion', 'failure'), ('event', 'push'), ('status', 'in_progress'), ('id', 18),
                   ('head_sha', B_SHA), ('path', '.github/workflows/ci.yml'), ('repository', {'full_name': 'x/y'})]
        for field, value in refused:
            bad = dict(self.run_record(), **{field: value})
            with self.assertRaises(ValueError, msg=field):
                evidence.verify_run(bad, C_SHA, 17, evidence.BRANCHES['candidate'])
        # 1.0.1 (D1): the branch is a run argument the approval binds; the run's head_branch must equal it, and only a plain name passes.
        evidence.verify_run(self.run_record(branch='release/1.0.1'), C_SHA, 17, 'release/1.0.1')
        with self.assertRaises(ValueError):
            evidence.verify_run(self.run_record(branch='main'), C_SHA, 17, 'release/1.0.1')
        for bad in ('', '../main', 'a b', 'main/', '-x', 'a//b', 'x.lock', 'a..b', None):
            with self.assertRaises(ValueError, msg=repr(bad)):
                evidence.verify_run(self.run_record(branch=bad), C_SHA, 17, bad)

    def test_artifact_directory(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = make_artifacts(Path(tmp) / 'rc2', C_SHA, 7, '1.0.0-rc.2')
            chain = evidence.verify_artifact_dir(root, C_SHA, 7, '1.0.0-rc.2')
            self.assertEqual(chain['installerName'], 'Devbox Accept_1.0.0-rc.2_x64-setup.exe')
            self.assertEqual((chain['prod']['channel'], chain['accept']['channel'], chain['linux']['version']), ('prod', 'accept', '1.0.0-rc.2'))
            for args in [(root, C_SHA, 7, '1.0.0-rc.1'), (root, B_SHA, 7, '1.0.0-rc.2'), (root, C_SHA, 8, '1.0.0-rc.2')]:
                with self.assertRaises(ValueError, msg=repr(args[1:])):
                    evidence.verify_artifact_dir(*args)
            with self.assertRaises(ValueError):
                evidence.verify_receipt(root / 'devbox-setup', C_SHA, 7, channel='accept')
            with self.assertRaises(ValueError):
                evidence.verify_receipt(root / 'devbox-setup-accept', C_SHA, 7, channel='prod')
            digest = evidence.artifact_digest(root)
            prod = next((root / 'devbox-setup').glob('*.exe'))
            prod.write_bytes(prod.read_bytes() + b'x')
            self.assertNotEqual(evidence.artifact_digest(root), digest)
            (root / 'extra').mkdir()
            with self.assertRaises(ValueError):
                evidence.verify_artifact_dir(root, C_SHA, 7, '1.0.0-rc.2')
            rc1 = make_artifacts(Path(tmp) / 'rc1', B_SHA, 5, '1.0.0-rc.1')
            self.assertEqual(evidence.verify_artifact_dir(rc1, B_SHA, 5, '1.0.0-rc.1')['version'], '1.0.0-rc.1')

    @unittest.skipUnless(os.environ.get('S7_LIVE_ARTIFACTS') == '1', 'live artifacts: set S7_LIVE_ARTIFACTS=1 with s7/test-binding.json')
    def test_live_artifacts(self):
        binding_file = common.verification_root() / 's7' / 'test-binding.json'
        if not binding_file.is_file():
            self.skipTest('s7/test-binding.json absent')
        binding = json.loads(binding_file.read_text())
        for side in ('candidate', 'baseline'):
            row = binding.get(side)
            if not row:
                continue
            directory = evidence.artifact_dir(common.verification_root() / 's7', row['artifacts'])
            chain = evidence.verify_artifact_dir(directory, row['sha'], row['runId'], row['version'])
            self.assertEqual(chain['installerSha256'], row.get('installerSha256', chain['installerSha256']))


class EvidenceRoot(unittest.TestCase):
    def test_root_rules(self):
        with tempfile.TemporaryDirectory() as tmp:
            base, s7 = fake_common_dir(tmp)
            s7.chmod(0o755)
            with self.assertRaises(ValueError):
                common.evidence_root(None, create=False, base=base)  # mode 755: the controller chmods 700 first
            s7.chmod(0o700)
            self.assertEqual(common.evidence_root(None, create=False, base=base), s7)
            for bad in [str(Path(tmp) / 'outside'), str(s7) + '/../s7', 'relative/s7']:
                with self.assertRaises(ValueError, msg=bad):
                    common.evidence_root(bad, create=True, base=base)
            (s7 / 'real').mkdir(mode=0o700)
            (s7 / 'link').symlink_to(s7 / 'real')
            with self.assertRaises(ValueError):
                common.evidence_root(str(s7 / 'link'), create=False, base=base)
            made = common.evidence_root(str(s7 / 'sub'), create=True, base=base)
            self.assertEqual(made.stat().st_mode & 0o777, 0o700)

    def test_stage_and_delegation_refuse_outside_runs(self):
        with tempfile.TemporaryDirectory() as tmp:
            base, s7 = fake_common_dir(tmp)
            s7.chmod(0o700)
            outside = Path(tmp) / 'evidence'
            outside.mkdir()
            root = lambda arg=None, create=True: common.evidence_root(arg, create, base=base)
            with patch.object(fixture, 'require_lock', NO_LOCK), patch.object(fixture, 'evidence_root', root), \
                    patch.object(fixture, 'inspect_accept_absent', side_effect=AssertionError('host read')):
                with self.assertRaises(ValueError):
                    fixture.stage(C_SHA, outside, 'wsl', {'drvfsAbsent': True}, root=str(s7))
                with self.assertRaises(ValueError):
                    fixture.delegate_windows(outside, C_SHA, str(s7))
            self.assertEqual(list(outside.iterdir()), [])


class Approval(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.tmp = Path(tmp.name)
        self.s7 = self.tmp / 's7'
        make_artifacts(self.s7 / 'cand-art' / 'artifacts', C_SHA, 7, '1.0.0-rc.2')
        self.binding = self.tmp / 'source-binding.json'
        self.binding.write_text(json.dumps({'schema': 2, 'candidate': {'sha': C_SHA, 'version': '1.0.0-rc.2', 'files': {}}, 'baseline': None}))
        self.answers = self.tmp / 'answers.json'
        self.answers.write_text(json.dumps(answers()))
        self.review = self.tmp / 'review-approval.json'
        self.argv = ['--flow', 'wsl-fresh', '--candidate-sha', C_SHA, '--candidate-run', '7', '--candidate-artifacts', 'cand-art',
                     '--windows-local', LOCAL, '--answers', str(self.answers), '--review', str(self.review)]
        args = driver.parse(self.argv)
        sides = driver.sides_of(args)
        sides['candidate']['artifactSha256'] = evidence.artifact_digest(evidence.artifact_dir(self.s7, 'cand-art'))
        binding = evidence.approval_binding(self.binding.read_bytes(), 'wsl-fresh', args.cases, self.answers.read_bytes(), sides['candidate'], None, LOCAL)
        self.good = {'status': 'APPROVE', 'helperSha256': evidence.helper_hashes(BASE), 'binding': binding}
        self.review.write_text(json.dumps(self.good))

    def gates(self, argv=None):
        with patch.object(driver_support, 'BINDING_FILE', self.binding):
            return driver.gates(driver.parse(argv or self.argv), root=self.s7)

    def test_matching_approval_passes(self):
        ctx = self.gates()
        self.assertEqual(ctx['approval'], self.good['binding'])
        self.assertIsNone(ctx['approval']['baseline'])

    def test_helper_part_refuses_a_code_change(self):
        bad = copy.deepcopy(self.good)
        bad['helperSha256']['driver.py'] = '0' * 64
        self.review.write_text(json.dumps(bad))
        with self.assertRaisesRegex(ValueError, '^helperSha256:'):
            self.gates()
        with tempfile.TemporaryDirectory() as tmp:
            (Path(tmp) / 'a.py').write_text('x = 1\n')
            review = Path(tmp) / 'r.json'
            review.write_text(json.dumps({'status': 'APPROVE', 'helperSha256': evidence.helper_hashes(tmp), 'binding': {}}))
            evidence.verify_review(tmp, review, {})
            (Path(tmp) / 'a.py').write_text('x = 2\n')
            with self.assertRaisesRegex(ValueError, '^helperSha256:'):
                evidence.verify_review(tmp, review, {})

    def test_binding_part_refuses_a_new_run_sha_or_answer(self):
        argv = list(self.argv)
        argv[argv.index('--candidate-run') + 1] = '8'
        with self.assertRaisesRegex(ValueError, '^binding:'):
            self.gates(argv)
        self.answers.write_text(json.dumps(answers(Q3=True)))
        with self.assertRaisesRegex(ValueError, '^binding:'):
            self.gates()
        self.answers.write_text(json.dumps(answers()))
        self.gates()
        argv = list(self.argv)
        argv[argv.index('--candidate-sha') + 1] = B_SHA
        with self.assertRaisesRegex(ValueError, 'Source binding differs'):
            self.gates(argv)  # the bound source still names the old SHA
        self.binding.write_text(json.dumps({'schema': 2, 'candidate': {'sha': B_SHA, 'version': '1.0.0-rc.2', 'files': {}}, 'baseline': None}))
        with self.assertRaisesRegex(ValueError, '^binding:'):
            self.gates(argv)  # rebound to a new SHA: the helper part still matches, only the binding part refuses

    def test_unbound_refuses(self):
        with patch.object(driver_support, 'BINDING_FILE', self.tmp / 'absent.json'):
            with self.assertRaisesRegex(ValueError, 'UNBOUND'):
                driver.gates(driver.parse(self.argv), root=self.s7)

    def test_main_refuses_before_any_host_action(self):
        guards = [patch.object(driver, 'require_lock', side_effect=AssertionError('lock')),
                  patch.object(driver_support, 'command', side_effect=AssertionError('host command')),
                  patch.object(driver, 'verify_source', side_effect=AssertionError('reached verify_source')),
                  patch.object(driver.os, 'chdir', side_effect=AssertionError('chdir')),
                  patch.object(driver, 'Session', side_effect=AssertionError('session')),
                  patch.object(driver_support, 'BINDING_FILE', self.binding),
                  patch.object(driver_support, 'evidence_root', lambda arg=None, create=True: self.s7)]
        for guard in guards:
            guard.start()
            self.addCleanup(guard.stop)
        self.answers.write_text(json.dumps(answers(Q1=True)))  # answers.json differs from the approved bytes
        with self.assertRaisesRegex(ValueError, '^binding:'):
            driver.main(self.argv)
        self.answers.write_text(json.dumps(answers()))
        bad = copy.deepcopy(self.good)
        bad['helperSha256']['wsl_daemon.py'] = '0' * 64  # a code change
        self.review.write_text(json.dumps(bad))
        with self.assertRaisesRegex(ValueError, '^helperSha256:'):
            driver.main(self.argv)
        self.review.write_text(json.dumps(self.good))
        argv = list(self.argv)
        argv[argv.index('--candidate-run') + 1] = '9'  # a new run
        with self.assertRaisesRegex(ValueError, '^binding:'):
            driver.main(argv)

    def test_arguments(self):
        self.assertEqual(driver.parse(self.argv).answers, str(self.answers))
        art, base_art = ['--candidate-artifacts', 'cand-art'], ['--baseline-artifacts', 'base-art']
        defaults = driver.parse(['--flow', 'wsl-fresh', '--candidate-sha', C_SHA, '--candidate-run', '7', '--windows-local', LOCAL] + art)
        self.assertEqual((defaults.answers, defaults.review), (str(BASE / 'answers.json'), str(BASE / 'review-approval.json')))
        self.assertEqual(Path(defaults.worktree).resolve(), Path.cwd())
        bad = [['--flow', 'wsl-upgrade', '--candidate-sha', C_SHA, '--candidate-run', '7', '--windows-local', LOCAL] + art + base_art,
               ['--flow', 'wsl-fresh', '--candidate-sha', C_SHA, '--candidate-run', '7', '--baseline-sha', B_SHA, '--baseline-run', '5',
                '--windows-local', LOCAL] + art,
               ['--flow', 'wsl-fresh', '--candidate-sha', 'C' * 40, '--candidate-run', '7', '--windows-local', LOCAL] + art,
               ['--flow', 'wsl-fresh', '--candidate-sha', C_SHA, '--candidate-run', '0', '--windows-local', LOCAL] + art,
               ['--flow', 'wsl-fresh', '--candidate-sha', C_SHA, '--candidate-run', '7', '--windows-local', '/mnt/c/Users/u'] + art,
               ['--flow', 'fresh', '--candidate-sha', C_SHA, '--candidate-run', '7', '--windows-local', LOCAL, '--distro', 'a b'] + art,
               ['--flow', 'upgrade', '--candidate-sha', C_SHA, '--candidate-run', '7', '--baseline-sha', C_SHA, '--baseline-run', '5',
                '--windows-local', LOCAL, '--distro', 'Ubuntu'] + art + base_art]
        for argv in bad:
            with self.assertRaises(SystemExit, msg=repr(argv)):
                with patch('sys.stderr'):
                    driver.parse(argv)
        up = driver.parse(['--flow', 'wsl-upgrade', '--candidate-sha', C_SHA, '--candidate-run', '7', '--baseline-sha', B_SHA,
                           '--baseline-run', '5', '--windows-local', LOCAL] + art + base_art)
        self.assertEqual(sorted(driver.sides_of(up)), ['baseline', 'candidate'])


class CaseSelection(unittest.TestCase):
    def test_selection(self):
        self.assertEqual(driver.selected_cases('wsl-fresh'), evidence.FLOWS['wsl-fresh'])
        self.assertEqual(driver.selected_cases('fresh', 'G1,G2'), ['G1', 'G2'])
        self.assertEqual(driver.selected_cases('fresh', 'A1,A2,W1-AB,A6'), ['A1', 'A2', 'W1-AB', 'A6'])
        self.assertEqual(driver.selected_cases('wsl-upgrade', 'U1,CS5'), ['U1', 'CS5'])
        for flow, bad in [('fresh', 'W1-AB'), ('fresh', 'A2'), ('fresh', 'A2,A1'), ('fresh', 'A1,A1'), ('fresh', 'A3'), ('wsl-fresh', 'A1'),
                          ('wsl-upgrade', 'CS3'), ('upgrade', 'G1')]:
            with self.assertRaises(ValueError, msg=bad):
                driver.selected_cases(flow, bad)


class NativeScripts(unittest.TestCase):
    """Static only (no Windows): the parser check runs in validate.py --powershell-parse."""
    LIFECYCLE = (BASE / 'native-lifecycle.ps1').read_text()

    def block(self, action):
        start = self.LIFECYCLE.index("if ($Action -eq '%s')" % action)
        end = self.LIFECYCLE.find("\nif ($Action -eq '", start + 1)
        return self.LIFECYCLE[start:end if end > 0 else len(self.LIFECYCLE)]

    def test_uninstall_poll_before_throw(self):
        text = self.block('uninstall')
        throw = text.index("throw ('Uninstaller left accept registration")
        self.assertLess(text.index('AddSeconds(30)'), throw)
        self.assertLess(text.index('Start-Sleep -Milliseconds 200'), throw)
        self.assertLess(text.index('registryWaitMs'), throw)
        self.assertFalse([line for line in text.splitlines() if 'Remove-Item' in line and 'Uninstall' in line])
        self.assertNotRegex(self.LIFECYCLE, r"Remove-Item[^\n]*Uninstall\\Devbox Accept")
        for name in ('state', 'removed', 'nsisKey', 'registryLeft'):
            self.assertIn('Add-Member -NotePropertyName ' + name + ' ', text)
        self.assertIn('[string]::Equals($value,$install,[StringComparison]::Ordinal)', self.LIFECYCLE)

    def test_upgrade_preconditions_before_the_installer(self):
        text = self.block('upgrade')
        start = text.index('Start-Process -FilePath $staged.setup')
        for check in ('$installs.Count -ne 1', '[string]::Equals([string]$native.install,$install', '$native.exeSha256 -ne $installs[0].exeSha256',
                      'An owned process is running', 'An unrecorded process runs the owned executable', '$staged=Check-Stage $Stage',
                      "$staged.side -ne 'candidate'"):
            self.assertLess(text.index(check), start, check)
        self.assertGreater(text.index('Second install did not change the executable'), start)
        self.assertIn('markerRecreated', text)
        self.assertIn('uninstallerReplaced', text)
        self.assertIn("Add-Member -NotePropertyName installs -NotePropertyValue (@($installs)+@($row))", text)
        stage = self.LIFECYCLE[self.LIFECYCLE.index('function Check-Stage'):self.LIFECYCLE.index('function Install-Row')]
        self.assertIn('Installer hash mismatch', stage)
        self.assertIn('\\\\(baseline|candidate)$', stage)
        install = self.block('install')
        self.assertLess(install.index('This run already installed'), install.index('Check-Stage $Stage'))

    def test_reseal_accepts_only_setup_managed_changes(self):
        with tempfile.TemporaryDirectory() as tmp:
            unit = Path(tmp) / 'user'
            unit.mkdir()
            managed = unit / 'devbox-accept@.service'
            other = unit / 'devbox-accept-extra.service'
            for item in (managed, other):
                item.write_bytes(wsl_owned.SETUP_MARKER + b'v1\n')
            sha = hashlib.sha256(wsl_owned.SETUP_MARKER + b'v1\n').hexdigest()
            m = {'token': 'owned-123456abcdef', 'sourceSha': C_SHA, 'absentBefore': [str(managed), str(other)],
                 'sealedPaths': [{'path': str(managed), 'kind': 'file', 'sha256': sha}, {'path': str(other), 'kind': 'file', 'sha256': sha}]}
            path = Path(tmp) / 'ownership.json'
            with patch.object(wsl_owned, 'UNIT', unit):
                managed.write_bytes(wsl_owned.SETUP_MARKER + b'v2\n')
                result = wsl_owned.reseal(path, copy.deepcopy(m))
                self.assertEqual([c['path'] for c in result['resealed']], [str(managed)])
                managed.write_bytes(b'unmarked\n')
                with self.assertRaises(ValueError):
                    wsl_owned.reseal(path, copy.deepcopy(m))
                managed.write_bytes(wsl_owned.SETUP_MARKER + b'v1\n')
                other.write_bytes(wsl_owned.SETUP_MARKER + b'v2\n')
                with self.assertRaises(ValueError):
                    wsl_owned.reseal(path, copy.deepcopy(m))

    def test_hello_follows_phase_version(self):
        self.assertEqual(wsl_owned.hello({'phaseVersion': '1.0.0-rc.1'})['version'], '1.0.0-rc.1')
        self.assertEqual(wsl_owned.hello({'phaseVersion': '1.0.0-rc.2'}),
                         {'type': 'hello', 'version': '1.0.0-rc.2', 'protocol': 1, 'client': 'cli', 'instance': 'accept'})
        for m in ({}, {'phaseVersion': ''}, {'phaseVersion': None}):
            with self.assertRaises(ValueError):
                wsl_owned.hello(m)

    def test_preflight_counts_nsis_key_as_accept(self):
        text = (BASE / 'native-observe.ps1').read_text()
        keys = text[text.index('$acceptKeys=@('):text.index('function OwnedShape')]
        lifecycle = (BASE / 'native-lifecycle.ps1').read_text()
        keys_after_uninstall = next(line for line in lifecycle.splitlines() if line.strip().startswith('$keys=@('))
        self.assertIn(r'HKCU:\Software\Classes\AppUserModelId\io.github.jihoon22lee.devbox.accept', keys_after_uninstall)
        self.assertIn("'HKCU:\\Software\\github\\Devbox Accept'", keys)
        self.assertIn("DevboxAccept-s7-", text)
        residue = text[text.index("if ($Action -eq 'residue')"):text.index("if ($Action -eq 'preflight')")]
        self.assertFalse(any(verb in residue for verb in ('Remove-', 'Set-', 'New-Item', 'Stop-')))

    def test_native_command_has_no_policy_flag(self):
        seen = {}

        def fake(argv, timeout=60, check=True):
            seen['argv'] = argv
            return Fake(stdout='{"ok":true}', returncode=0)
        stub = Fake(windows=lambda p: 'C:\\h\\' + Path(p).name)
        with patch.object(driver_windows, 'command', fake):
            self.assertEqual(driver.Session.native(stub, 'native-lifecycle.ps1', Action='install', Distro="Ub'untu"), {'ok': True})
            with self.assertRaises(ValueError):
                driver.Session.native(stub, 'native-observe.ps1', **{'Action; rm': 'x'})
        argv = seen['argv']
        self.assertEqual(argv[:4], [common.PS, '-NoProfile', '-NonInteractive', '-Command'])
        self.assertFalse(any('ExecutionPolicy' in a or a == '-File' for a in argv))
        self.assertIn("-Distro 'Ub''untu'", argv[4])
        self.assertIn("-HelperRoot 'C:\\h\\harness'", argv[4])

    def test_console_watch_is_one_long_lived_process(self):
        seen = {}

        class Started:
            def __init__(self, script, limit=200):
                seen.update(script=script, limit=limit)
        stub = Fake(windows=lambda p: 'C:\\h\\' + Path(p).name)
        with patch.object(common, 'LineProcess', Started):
            driver.NativeOps(stub).console_watch('240f00aa-1234abcd', 3600)
        for part in ("native-observe.ps1')", "-Action 'console-watch'", "-Nonce '240f00aa-1234abcd'", "-WatchSeconds '3600'", "-IntervalMs '250'"):
            self.assertIn(part, seen['script'])
        self.assertNotIn('ExecutionPolicy', seen['script'])
        self.assertEqual(seen['limit'], 3600 * 1000 // 250 + 100)  # every sample of the longest watch is kept


class Decisions(unittest.TestCase):
    def clean(self, **extra):
        out = {'prodComparison': {'status': 'PASS'}, 'retainedResources': [], 'acceptAbsentAfter': {'status': 'PASS', 'wsl': {'absentPaths': []},
                                                                                                        'native': {'acceptAbsent': True}},
               'cleanup': [{'action': 'quit', 'status': 'PASS'}, {'action': 'windows', 'status': 'PASS'}, {'action': 'stage', 'status': 'NOT_RUN'}]}
        out.update(extra)
        return out

    def test_a6_needs_the_accept_absent_proof(self):
        self.assertEqual(driver.a6_decision(self.clean()), ('PASS', None))
        for bad in [self.clean(acceptAbsentAfter=None), self.clean(acceptAbsentAfter={'status': 'PASS', 'wsl': {}, 'native': {'acceptAbsent': False}}),
                    self.clean(acceptAbsentAfter={'status': 'PASS', 'native': {'acceptAbsent': True}}),
                    self.clean(acceptAbsentAfter={'status': 'PASS', 'wsl': {'absentPaths': []}}),
                    self.clean(acceptAbsentAfter={'status': 'FAIL'}), self.clean(prodComparison={'status': 'FAIL'}),
                    self.clean(retainedResources=['x']), self.clean(cleanup=[{'action': 'windows', 'status': 'FAIL'}]),
                    self.clean(cleanup=[{'action': 'windows', 'status': 'NOT_RUN'}])]:
            self.assertEqual(driver.a6_decision(bad)[0], 'FAIL')

    def test_m4(self):
        self.assertEqual(driver.m4_decision(self.clean(), True), ('PASS', None, None))
        status, reason, partial = driver.m4_decision(self.clean(), False)
        self.assertEqual((status, reason, partial), ('NOT_RUN', evidence.reason('R-IOP½'), ['wsl']))
        self.assertEqual(driver.m4_decision(self.clean(retainedResources=['x']), False)[0], 'FAIL')

    def test_tmux_linux_half(self):
        old, new = {'version': '3.4', 'extendedKeys': 'extended-keys off'}, {'version': '3.5a', 'extendedKeys': 'extended-keys on'}
        self.assertEqual(driver.tmux_decision(old, new), ('PASS', None))
        self.assertEqual(driver.tmux_decision(new, new)[0], 'NOT_RUN')
        self.assertEqual(driver.tmux_decision(old, old)[0], 'NOT_RUN')
        self.assertEqual(driver.tmux_decision(old, {'version': '3.5', 'extendedKeys': 'extended-keys off'})[0], 'FAIL')
        self.assertEqual(driver.tmux_decision({'version': '3.4', 'extendedKeys': 'extended-keys on'}, new)[0], 'FAIL')

    def test_k1x_default_and_w1_d_texts(self):
        recorded = []
        stub = Fake(answers=answers(), case_result=lambda *a, **k: recorded.append(a))
        driver.Session.tmux_upgrade(stub, None)
        self.assertEqual(recorded[0][:2], ('K1X-TMUXUP', 'NOT_RUN'))
        self.assertIn(evidence.ROW_TEXT['K1X-TMUXUP.default'], recorded[0][3])
        self.assertIn(evidence.ROW_TEXT['K1X-TMUXUP.key'], recorded[0][3])
        with tempfile.TemporaryDirectory() as tmp, patch.object(w1_windows, 'require_lock', NO_LOCK):
            for q4, expected in ((False, evidence.ROW_TEXT['W1-D.default']), (True, None)):
                rows = []
                w1 = w1_windows.W1(None, None, lambda *a, **k: rows.append(a), tmp, None, answers(Q4=q4), 'm' * 20, None)
                w1.run({'W1-D'})
                self.assertEqual(rows[0][:2], ('W1-D', 'NOT_RUN'))
                if expected:
                    self.assertEqual(rows[0][3], expected)
                self.assertNotIn('winget', rows[0][3])
