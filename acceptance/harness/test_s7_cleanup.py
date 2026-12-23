from test_s7_support import harness_readme
import validate
from pathlib import Path
from unittest.mock import patch
import agents_live
import ast
import common
import contextlib
import driver
import evidence
import fixture
import hashlib
import inspect
import io
import json
import os
import shutil
import socket
import sys
import tempfile
import unittest
from test_s7_agent_fakes import RUN3_PI, RUN3_PI_ABOVE, RUN3_PI_TAIL, RUN3_PI_TOP, TOKEN, screen_pane, tmux_out
from test_s7_support import BASE, B_SHA, C_SHA, Fake, FakeClock, FakeTmux, NONCE, NO_LOCK, answers, completed, wsl_owned


class FixR3OutputBound(unittest.TestCase):
    """Round 3 item 2 (R3-M2): codex's output-detected waits, H2X-RESUME (b), H2X-SCREENS and P1X (a), pass the same
    bound as the folder-trust rows; claude's hook-detected permission prompt (approval_row: P1, U1 추가) keeps 2 s."""

    def test_each_caller_passes_its_bound(self):
        calls = {}

        def visit(node, function):
            for child in ast.iter_child_nodes(node):
                name = child.name if isinstance(child, ast.FunctionDef) else function
                if isinstance(child, ast.Call) and getattr(child.func, 'id', None) == 'waiting_checks':
                    case = child.args[1].value if isinstance(child.args[1], ast.Constant) else name
                    calls[case] = {k.arg: ast.unparse(k.value) for k in child.keywords}
                visit(child, name)
        for file in validate.AGENT_MODULES:
            visit(ast.parse((BASE / file).read_text()), None)
        output = "TIMEOUTS['trustAttention']"
        self.assertEqual(calls, {'trust_row': {'bound': output, 'since': "seen['screen']"}, 'H2X-RESUME': {'bound': output},
                                 'H2X-SCREENS': {'bound': output}, 'P1X': {'bound': output},
                                 'approval_row': {}, 'H1X-SHELL': {}, 'H2X-FEEDBACK': {}, 'H3X-SHELL': {}})
        # No bound is the hook-detected 2 s, from the call.
        self.assertIsNone(inspect.signature(agents_live.waiting_checks).parameters['bound'].default)
        self.assertEqual((agents_live.TIMEOUTS['attention'], agents_live.TIMEOUTS['trustAttention']), (2, 7.0))


class FixR3Mask(unittest.TestCase):
    """Round 3 item 3 (R3-M1): key-shaped tokens are masked inside a line. The whole-line rule is unchanged, the phrase
    "API key" stays readable (round 2 item 1 needs it), and OIDs, sha256 hex, ids and fixture paths stay as they are."""
    KEYS = {'sk': 'sk-ant-api03-' + 'Ab9_x-' * 8, 'proj': 'sk-proj-' + 'x1Y2z3' * 4, 'ghp': 'ghp_' + 'A1b2' * 9, 'gho': 'gho_' + 'c' * 20,
            'ghu': 'ghu_' + 'D4' * 12, 'ghs': 'ghs_' + 'e5' * 15, 'ghr': 'ghr_' + 'F6' * 11, 'pat': 'github_pat_' + '11ABCDEFG0_' * 4,
            'slack': 'xoxb-' + '1234567890-abcdefghij', 'aws': 'AKIA' + 'IOSFODNN7EXAMPLE', 'google': 'AIza' + 'SyD-' + 'a1_B' * 7 + 'c2d',
            'uuid': '123e4567-e89b-12d3-a456-426614174000'}

    def test_each_shape_is_masked(self):
        for name, key in self.KEYS.items():
            for line, masked in (('export ANTHROPIC_AUTH=%s' % key, 'export ANTHROPIC_AUTH=[masked]'), ('using "%s" now' % key, 'using "[masked]" now'),
                                 ('(%s)' % key, '([masked])')):
                self.assertEqual(common.redact([line]), [masked], name)
                self.assertNotIn(key, common.redact_text(line) + json.dumps(common.redact_json({'auth': key})), name)
        self.assertEqual(len(self.KEYS['google']), 39)
        for line, masked in (('ssh key=hunter2 rest', 'ssh key=[masked] rest'), ('the key: v4lue', 'the key: [masked]'),
                             ('AWS_ACCESS_KEY_ID: ' + self.KEYS['aws'], 'AWS_ACCESS_KEY_ID: [masked]')):
            self.assertEqual(common.redact([line]), [masked])
        # The value after token, secret or password is masked too; redact() still blanks those lines whole, as before.
        for word in ('key', 'token', 'secret', 'password'):
            self.assertEqual(common.mask_line('my %s = abc123 x' % word), 'my %s = [masked] x' % word)
            self.assertEqual(common.mask_line('my %s:abc123' % word), 'my %s:[masked]' % word)
        self.assertEqual(common.redact(['session token: abc', 'Bearer x', 'sk-abcdefgh1', 'mail me@example.com']),
                         ['[redacted]', '[redacted]', '[redacted]', 'mail [email]'])

    def test_api_key_phrase_stays_readable(self):
        for line in (' Your API key is missing ', 'Enter your API key:', '  Paste your API key below', 'Set an API key in settings'):
            self.assertEqual(common.redact([line]), [line])
        self.assertEqual(common.redact(['API key: ' + self.KEYS['sk']]), ['API key: [masked]'])
        self.assertEqual(agents_live.bounded(['  API key: ' + self.KEYS['proj'] + ' (saved)']), ['  API key: [masked] (saved)'])

    def test_ids_hashes_and_fixture_paths_stay(self):
        oid, digest = '0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c', hashlib.sha256(b's7').hexdigest()
        hexid = '0123456789abcdef0123456789abcdef'
        lines = ['commit ' + oid, '"headOid": "%s",' % oid, 'sha256 ' + digest, '"installerSha256": "%s"' % digest, 'agent a' + hexid,
                 'terminal t' + hexid, 'project ' + hexid, '/tmp/devbox-s7-fixture-0123abcd-89abcdef/P-SUB-agents/s7-0123456789ab-500',
                 'runs/0123abcd-89abcdef/cases/CL3.json', 'agent/s7-0123456789ab-501',
                 'devbox-accept-agent-a' + hexid + '.scope', 'devbox-accept-agent-a' + hexid + '-12.scope', '"unit": "devbox-accept-run-%s.service"' % hexid]
        self.assertEqual(common.redact(lines), lines)
        # The mask needs a token boundary before `sk-`; the unchanged whole-line rule (`sk-[a-z0-9]{8}`) still blanks it.
        self.assertEqual(common.mask_line('task-0123456789abcdef0123 is done'), 'task-0123456789abcdef0123 is done')
        self.assertEqual(common.redact(['task-0123456789abcdef0123 is done']), ['[redacted]'])


class FixR3Readme(unittest.TestCase):
    """Round 3 item 4 (R3-M3): the README names the new candidate's run, not run 2's."""

    def test_no_stale_candidate_run(self):
        text = harness_readme()
        self.assertNotIn('41377466587', text)
        self.assertIn('CANDRUN=41423905881', text)


class FixR4PiCutBanner(unittest.TestCase):
    """Round 4 item 1 (Rulings 87, 88): pi's update banner cut at the capture's top edge. Rows 0 and 1 that are exactly
    the banner's last two lines, stripped as pi_banners strips them, are the banner: when every `update` hit falls inside
    them or inside whole banners, pi does not stop, and the notice is kept like the whole banner, with "cut": true.
    Nothing else is widened."""

    def test_run3_capture_is_not_a_stop(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        m = {'nonce': NONCE, 'terminalIds': ['t1'], 'agents': {}}
        pane, tmux = screen_pane('', m)
        live = agents_live.Live(lambda method, params: {}, lambda: m, lambda *a, **k: None, Path(tmp.name), answers(), NONCE, pane, None,
                                clock=FakeClock(), home=tmp.name)
        pane.begin('K1X-SEND')
        tmux.screen = tmux_out(RUN3_PI_ABOVE + RUN3_PI[:-1])  # an earlier capture: the whole banner in the window's first rows
        live.capture('K1X-SEND', 't1', 'pi')
        tmux.screen = tmux_out(RUN3_PI_ABOVE + RUN3_PI)  # one row more: the window's last 60 rows lose the banner's first line
        self.assertEqual(live.capture('K1X-SEND', 't1', 'pi'), RUN3_PI)
        self.assertIsNone(pane.stopped)
        live.finish('K1X-SEND', 'PASS')
        row = json.loads((Path(tmp.name) / 'cases' / 'K1X-SEND.json').read_text())
        self.assertEqual(row['passiveNotices'], [{'lines': agents_live.redact(RUN3_PI_ABOVE + RUN3_PI_TOP[:2]), 'seen': 1},
                                                 {'lines': agents_live.redact(RUN3_PI_TOP[:2]), 'seen': 1, 'cut': True}])

    def test_a_short_capture_is_cut_at_its_top_too(self):
        """Run 3's captures are 50 rows: the pane's own top cuts as the 60-line window's does, so the rule has no length."""
        lines = RUN3_PI_TOP + [''] * (50 - len(RUN3_PI_TOP) - len(RUN3_PI_TAIL)) + RUN3_PI_TAIL
        pane, _ = screen_pane(tmux_out(lines))
        pane.begin('K1X-SEND')
        self.assertEqual(pane.capture('t1', 'pi'), lines)
        self.assertEqual((pane.stopped, [(n['lines'], n.get('cut')) for n in pane.notices]), (None, [(agents_live.redact(RUN3_PI_TOP[:2]), True)]))

    def test_other_patterns_are_still_checked(self):
        pane, _ = screen_pane(tmux_out(RUN3_PI_ABOVE + RUN3_PI[:-1] + ['  /login to continue']))
        pane.begin('K1X-SEND')
        with self.assertRaises(agents_live.StopPrompt) as caught:
            pane.capture('t1', 'pi')
        self.assertEqual((caught.exception.pattern, [m['index'] for m in caught.exception.matches]), ('login', [59]))
        self.assertEqual([(n['lines'], n.get('cut')) for n in pane.notices], [(agents_live.redact(RUN3_PI_TOP[:2]), True)])

    def test_the_banners_last_line_alone_is_not_a_notice(self):
        pane, _ = screen_pane(tmux_out(RUN3_PI_TOP[1:] + RUN3_PI_TAIL))  # it matches no pattern
        pane.begin('K1X-SEND')
        self.assertEqual(pane.capture('t1', 'pi'), RUN3_PI_TOP[1:] + RUN3_PI_TAIL)
        self.assertEqual((pane.stopped, pane.notices), (None, []))

    def test_everything_else_still_stops(self):
        bottom = RUN3_PI_TAIL[:-1] + RUN3_PI_ABOVE + RUN3_PI_TOP[:1]  # the banner's first two lines at the bottom, which never cuts
        cases = [(RUN3_PI_ABOVE + RUN3_PI[:-1] + ['Update now? (y/n)'], 'pi', [0, 59]),  # the cut banner and another update line
                 (['', '', ''] + RUN3_PI_TOP + RUN3_PI_TAIL, 'pi', [3]),  # its last two lines, but not at row 0
                 (RUN3_PI_ABOVE + RUN3_PI_TAIL, 'pi', [0]),  # a lone `Update Available`
                 (RUN3_PI_ABOVE + RUN3_PI_TOP[1:] + RUN3_PI_TAIL, 'pi', [0]),  # its first and last lines
                 (RUN3_PI_TOP[:1] + RUN3_PI_TOP[2:] + RUN3_PI_TAIL, 'pi', [0]),  # its second line alone at row 0
                 ([RUN3_PI_TOP[0].replace('1.5.0', 'v1.5.0')] + RUN3_PI_TOP[1:] + RUN3_PI_TAIL, 'pi', [0]),  # not exactly its line
                 (bottom, 'pi', [len(bottom) - 2, len(bottom) - 1])]
        cases += [(RUN3_PI_ABOVE + RUN3_PI, tool, [0]) for tool in ('claude', 'codex', 'opencode', None)]  # the cut banner, pi only
        for lines, tool, indexes in cases:
            pane, _ = screen_pane(tmux_out(lines))
            pane.begin('K1X-SEND')
            with self.assertRaises(agents_live.StopPrompt, msg=(tool, lines[0])) as caught:
                pane.capture('t1', tool)
            self.assertEqual((caught.exception.pattern, [m['index'] for m in caught.exception.matches]), ('update', indexes), (tool, lines[0]))
            self.assertEqual(pane.notices, [], (tool, lines[0]))


class FixR4AbsentRoot(unittest.TestCase):
    """Round 4 item 3 (review 2 §3.3, N1): a WSL restart empties the tmpfs /tmp, and the fixture root with it. The owned
    recovery (README §5: wsl-owned.py seal, reseal and cleanup) then goes on when lstat proves the root absent. It skips
    only the root's own steps and removes every other owned resource by its manifest and seal rows, with "fixtureRoot":
    "absent". A root that exists but is not the owned one still refuses, and the run itself is unchanged."""

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.tmp = Path(tmp.name)
        parent = patch.object(fixture, 'FIXTURE_PARENT', self.tmp)
        parent.start()
        self.addCleanup(parent.stop)
        self.root = fixture.fixture_root(TOKEN)
        self.unit = self.tmp / 'home/.config/systemd/user'
        self.templates = dict(zip(wsl_owned.INSTANCE_UNITS, (self.unit / name for name in ('devbox-accept@.service', 'devbox-accept@.socket',
                                                                                             'devbox-accept-tmux@.service'))))
        self.config, self.share = self.tmp / 'home/.config/devbox-accept', self.tmp / 'home/.local/share/devbox-accept'
        self.data, self.socket = self.tmp / 'home/.local/share/devbox/accept', self.tmp / 'run/devbox-accept.sock'
        self.dropin = self.unit / 'devbox-accept@accept.service.d'
        self.wants = self.unit / 'default.target.wants/devbox-accept@accept.service'
        # The accept paths in fixture.accept_paths order. The owned tmux socket lived in /tmp, so the restart took it.
        self.paths = [self.config, self.share, self.data, self.socket, *self.templates.values(), self.dropin, self.tmp / 'tmux-1000/devbox-accept',
                      self.wants]
        self.path = self.tmp / 'runs/r1' / ('ownership-' + TOKEN + '.json')
        self.calls, self.stopped = [], set()

    def interrupted(self, flow='wsl-fresh'):
        """A run killed after setup and before its seal: the stage's owned folders and files, the install's folder, setup's
        units, a wants link and the socket. The manifest is the stage's: its sealedPaths holds only the stage's folders."""
        marker = json.dumps({'token': TOKEN, 'sourceSha': C_SHA})
        fixture.create_root(self.root, TOKEN, C_SHA)
        (self.root / 'P-CL').mkdir()
        vault = self.root / ('custom-vault-' + TOKEN[6:])
        vault.mkdir(mode=0o700)
        for folder in (self.config, self.dropin):
            folder.mkdir(mode=0o700, parents=True)
            (folder / fixture.MARKER).write_text(marker)
        files = {vault / ('s7-vault-' + TOKEN + '.md'): TOKEN + '\n' + C_SHA + '\n', self.config / 'config.toml': '[pc]\nname = "s7-accept-fixture"\n',
                 self.dropin / '90-s7-owned-resources.conf': '[Service]\nNice=10\n'}
        for path, text in files.items():
            path.write_text(text)
        (self.share / 'bin').mkdir(parents=True)
        (self.share / 'bin' / ('devbox-' + 'f' * 64)).write_bytes(b'linux artifact')
        for template in self.templates.values():
            template.write_bytes(wsl_owned.SETUP_MARKER + b'[Unit]\n')
        self.wants.parent.mkdir()
        self.wants.symlink_to(self.templates['devbox-accept@accept.service'])
        self.socket.parent.mkdir(exist_ok=True)
        with socket.socket(socket.AF_UNIX) as listener:
            listener.bind(str(self.socket))
        created = [{'path': str(path), 'sha256': hashlib.sha256(text.encode()).hexdigest()} for path, text in files.items()]
        created.append({'path': str(self.tmp / ('devbox-s7-p1x-' + TOKEN[6:])), 'sha256': hashlib.sha256(b'').hexdigest(), 'optional': True})
        self.m = {'channel': 'accept', 'token': TOKEN, 'nonce': TOKEN[6:], 'sourceSha': C_SHA, 'flow': flow, 'fixtureRoot': str(self.root),
                  'projectPaths': {'P-CL': str(self.root / 'P-CL')}, 'absentBefore': [str(p) for p in self.paths],
                  'absentParentsBefore': [str(self.wants.parent)], 'createdFiles': created, 'agentIds': ['a1'], 'runIds': [], 'terminalIds': [],
                  'sealedPaths': [{'path': str(folder), 'kind': 'directory'} for folder in (self.config, self.dropin)],  # fixture.stage owned_dir
                  'mcpProcesses': [], 'socketPath': str(self.tmp / 'no.sock')}
        self.path.parent.mkdir(parents=True, exist_ok=True)
        common.dump(self.path, self.m)

    @contextlib.contextmanager
    def owned_env(self, uid=None):
        """The lock, systemd and the accept allowlist, faked over the temp tree. The instance units run until stopped."""
        def run(argv, **kw):
            self.calls.append(list(argv))
            if list(argv[:3]) == ['systemctl', '--user', 'stop']:
                self.stopped.add(argv[3])
            return completed(argv)

        def state(name):
            if name not in self.templates:
                return {'LoadState': 'not-found', 'ActiveState': 'inactive'}
            return {'LoadState': 'loaded', 'ActiveState': 'inactive' if name in self.stopped else 'active', 'FragmentPath': str(self.templates[name])}
        with contextlib.ExitStack() as stack:
            for item in (patch.object(wsl_owned, 'require_lock', NO_LOCK), patch.object(wsl_owned, 'UNIT', self.unit),
                         patch.object(wsl_owned, 'accept_paths', lambda: list(self.paths)),
                         patch.object(wsl_owned, 'parent_candidates', lambda: [self.wants.parent]), patch.object(wsl_owned, 'unit_state', state),
                         patch.object(wsl_owned, 'accept_runtime_units', lambda: []), patch.object(wsl_owned.subprocess, 'run', run)):
                stack.enter_context(item)
            if uid is not None:
                stack.enter_context(patch.object(fixture.os, 'getuid', lambda: uid))
            yield

    def main(self, action, uid=None):
        """`wsl-owned.py <action> --ownership <manifest>`, as README §5 runs it."""
        out = io.StringIO()
        with self.owned_env(uid), patch.object(sys, 'argv', ['wsl-owned.py', action, '--ownership', str(self.path)]), contextlib.redirect_stdout(out):
            wsl_owned.main()
        return json.loads(out.getvalue())

    def left(self):
        return [str(p) for p in self.paths if p.exists() or p.is_symlink()]

    def test_seal_and_cleanup_go_on_without_the_root(self):
        self.interrupted()
        shutil.rmtree(self.root)  # the restart: the tmpfs /tmp starts empty
        sealed = self.main('seal')
        self.assertEqual((sealed['status'], sealed['fixtureRoot']), ('PASS', 'absent'))
        self.assertEqual(sorted(row['kind'] for row in sealed['sealedPaths']), ['directory'] * 3 + ['file'] * 3 + ['socket', 'symlink'])
        disk = json.loads(self.path.read_text())
        self.assertEqual({k: v for k, v in disk.items() if k != 'sealedPaths'}, {k: v for k, v in self.m.items() if k != 'sealedPaths'})
        self.assertEqual(self.main('cleanup'), {'status': 'PASS', 'productFailures': [], 'fixtureRoot': 'absent'})
        self.assertEqual(self.left(), [])
        self.assertFalse(self.wants.parent.exists())  # the recorded absent parent, now empty
        self.assertEqual(sorted(c[3] for c in self.calls if c[:3] == ['systemctl', '--user', 'stop']), sorted(wsl_owned.INSTANCE_UNITS))
        self.assertIn(['systemctl', '--user', 'daemon-reload'], self.calls)
        self.assertEqual([c for c in self.calls if c[0] == 'git'], [])  # no worktree step: the projects went with the root
        self.assertFalse(self.root.exists() or self.root.is_symlink())
        steps = json.loads((self.path.parent / 'cleanup-product-steps.json').read_text())
        self.assertEqual(steps['product'], [{'action': 'product', 'status': 'NOT_RUN', 'reason': 'fixture root absent'}])
        row = json.loads((self.path.parent / 'fixture-cleanup.json').read_text())
        self.assertEqual((row['status'], row['root'], row['fixtureRoot'], row['parents']),
                         ('PASS', str(self.root), 'absent', [{'path': str(self.wants.parent), 'state': 'removed'}]))

    def test_reseal_then_cleanup_after_an_interrupted_upgrade(self):
        """README §5's reseal case (review 5, R5-M1), here after the restart: sealed after rc.1, killed after rc.2's setup."""
        self.interrupted(flow='wsl-upgrade')
        self.assertNotIn('fixtureRoot', self.main('seal'))  # the run's first seal, while its root was there
        service = self.templates['devbox-accept@accept.service']
        service.write_bytes(wsl_owned.SETUP_MARKER + b'[Unit]\nDescription=rc.2\n')  # rc.2's setup rewrote its unit
        (self.data / 'agents').mkdir(parents=True)  # and the rc.2 daemon opened its data folder
        shutil.rmtree(self.root)
        with self.assertRaisesRegex(ValueError, 'Unit file ownership changed'):  # cleanup alone stops at the changed unit
            self.main('cleanup')
        self.assertNotIn('devbox-accept@accept.service', self.stopped)
        resealed = self.main('reseal')
        self.assertEqual((resealed['status'], resealed['fixtureRoot']), ('PASS', 'absent'))
        self.assertEqual([(c['path'], c.get('new', False)) for c in resealed['resealed']], [(str(self.data), True), (str(service), False)])
        self.assertEqual(self.main('cleanup'), {'status': 'PASS', 'productFailures': [], 'fixtureRoot': 'absent'})
        self.assertEqual(self.left(), [])

    def test_a_root_that_is_there_must_be_the_owned_one(self):
        self.interrupted()
        other = self.tmp / 'elsewhere'
        other.mkdir(mode=0o700)
        (other / fixture.MARKER).write_text(json.dumps({'token': TOKEN, 'sourceSha': C_SHA}))

        def owned(mode=0o700, marker=None):
            self.root.mkdir()
            self.root.chmod(mode)
            if marker is not None:
                (self.root / fixture.MARKER).write_text(json.dumps(marker))
        mine = {'token': TOKEN, 'sourceSha': C_SHA}
        damages = [('a file', lambda: self.root.write_text('x'), None), ('a symlink', lambda: self.root.symlink_to(other), None),
                   ('a dangling symlink', lambda: self.root.symlink_to(self.tmp / 'gone'), None), ('mode 0755', lambda: owned(0o755, mine), None),
                   ('not ours', lambda: owned(0o700, mine), os.getuid() + 1), ('no marker', owned, None),
                   ('another token', lambda: owned(0o700, dict(mine, token='owned-' + 'e' * 12)), None),
                   ('another source', lambda: owned(0o700, dict(mine, sourceSha=B_SHA)), None)]
        manifest, present = self.path.read_bytes(), self.left()
        for name, damage, uid in damages:
            if self.root.is_symlink() or self.root.is_file():
                self.root.unlink()
            elif self.root.exists():
                self.root.chmod(0o700)
                shutil.rmtree(self.root)
            damage()
            for action in ('seal', 'reseal', 'cleanup'):
                with self.assertRaises((ValueError, OSError), msg=(name, action)):
                    self.main(action, uid)
                self.assertEqual(self.calls, [], (name, action))  # refused before any process or removal
                self.assertEqual((self.left(), self.path.read_bytes()), (present, manifest), (name, action))

    def test_the_run_still_needs_the_root(self):
        self.interrupted()
        shutil.rmtree(self.root)
        present = self.left()
        for action in ('instance', 'rpc', 'restart-tmux'):
            with self.assertRaises(FileNotFoundError, msg=action):
                self.main(action)
        with self.owned_env():
            # The driver's own teardown cleanup, every RPC and load_owned keep requiring the root.
            for call in (lambda: wsl_owned.cleanup(self.path, self.m), lambda: wsl_owned.rpc_owned(self.path, 'system.info'),
                         lambda: wsl_owned.load_owned(self.path)):
                with self.assertRaises(FileNotFoundError):
                    call()
        self.assertEqual((self.calls, self.left()), ([], present))

    def test_a_present_root_behaves_as_before(self):
        for by in ('README §5', 'driver teardown'):
            self.interrupted()
            self.calls, self.stopped = [], set()
            self.assertNotIn('fixtureRoot', self.main('seal'))
            if by == 'README §5':
                result = self.main('cleanup')
            else:
                with self.owned_env():
                    result = wsl_owned.cleanup(self.path, json.loads(self.path.read_text()))
            self.assertEqual(result, {'status': 'PASS', 'productFailures': []}, by)
            self.assertEqual((self.left(), self.root.exists()), ([], False), by)
            steps = json.loads((self.path.parent / 'cleanup-product-steps.json').read_text())
            self.assertEqual(steps['product'], [{'action': 'product', 'status': 'NOT_RUN', 'reason': 'socket absent'}], by)
            self.assertEqual(sorted(json.loads((self.path.parent / 'fixture-cleanup.json').read_text())),
                             ['parents', 'productFailures', 'root', 'status', 'units'], by)


class FixR4U1Record(unittest.TestCase):
    """Round 4 item 4 (review 5, Note A): U1 (d) is record only (s7-14-matrix.md:193). An rc.1 MCP tools/list or
    devbox_agents call that raises or times out is kept, redacted and bounded, as rc1Mcp.error, and (d) is not run: it
    never fails U1 and never passes (d). U1 concludes from (a)-(c), on the driver's own guarded/classify path."""
    KEY = 'sk-ant-api03-' + 'Ab9_x-' * 8

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.dir = Path(tmp.name)
        self.rows = {}

    def record(self, case, status, files, reason=None, **extra):
        self.rows.setdefault(case, (status, reason))

    def rc1(self, fails=None):
        """The rc.1 MCP client after the upgrade. `fails` names the call that raises: TimeoutError is mcp_stdio's 10 s
        deadline, BrokenPipeError a process that is gone."""
        def tools_list():
            if fails == 'list':
                raise TimeoutError('MCP reply deadline: tools/list')
            return {'jsonrpc': '2.0', 'id': 2, 'result': {'tools': [{'name': 'devbox_agents'}, {'name': 'devbox_agent_send'}]}}

        def call(name, arguments):
            if fails == 'call':
                raise BrokenPipeError('MCP stdin closed: ' + 'x' * 400 + ' ' + self.KEY)
            return {'jsonrpc': '2.0', 'id': 3, 'result': {'content': [{'type': 'text', 'text': '[{"profile": "opencode"}]'}]}}
        return Fake(pairs=[{'request': 'tools/list', 'response': '(no reply within 10 s)'}], tools_list=tools_list, call=call)

    def u1(self, state, task=None):
        """u1_rows as upgrade_rows runs it: inside Session.guarded, whose classify() made an escaped error a U1 FAIL."""
        self.rows.clear()
        m = {'nonce': NONCE, 'terminalIds': [], 'agents': {'a1': {'terminalIds': ['t2']}}}
        clock = FakeClock()
        pane = agents_live.Pane(lambda: m, answers(), NONCE, run=FakeTmux(), clock=clock)
        live = agents_live.Live(lambda method, params: dict(task or {}), lambda: m, self.record, self.dir, answers(), NONCE, pane, None,
                                clock=clock, home=self.dir, windows_half=evidence.reason('R-IOP½'))
        stub = Fake(cases=['U1', 'U1X'], evidence=self.dir, journal_since=lambda t0: [], case_result=self.record,
                    pending=lambda case: case not in self.rows)
        with patch.object(agents_live, 'require_lock', NO_LOCK):
            driver.Session.guarded(stub, ['U1', 'U1X'], lambda selected: agents_live.u1_rows(live, state, selected, None))
        return self.dir / 'cases' / 'U1.json'

    def test_an_mcp_error_is_the_d_record(self):
        for fails in ('list', 'call'):
            path = self.u1({'claude': None, 'codex': None, 'rc1Mcp': self.rc1(fails)})
            self.assertEqual((self.rows['U1'][0], self.rows['U1X'][0]), ('NOT_RUN', 'NOT_RUN'), fails)  # never FAIL by itself
            self.assertIn('rc1Mcp.error', self.rows['U1'][1])
            row = json.loads(path.read_text())
            self.assertEqual((row['parts'], row['partial']), ({'a': None, 'b': None, 'c': None, 'd': None}, []), fails)  # never a PASS of (d)
            error = row['rc1Mcp']['error']
            if fails == 'list':
                self.assertEqual(row['rc1Mcp'], {'error': 'TimeoutError: MCP reply deadline: tools/list'})
            else:
                self.assertTrue(error.startswith('BrokenPipeError: x') and error.endswith(' [masked]'), error)
                self.assertLessEqual(len(error), len('BrokenPipeError: ') + 300)
            self.assertNotIn(self.KEY, path.read_text())
            self.assertFalse((self.dir / 'cases' / 'U1-error.json').exists())
            self.assertEqual(json.loads((self.dir / 'cases' / 'U1-mcp.json').read_text()), [{'request': 'tools/list', 'response': '(no reply within 10 s)'}])

    def test_u1_keeps_its_verdict_from_a_to_c(self):
        task = {'id': 'a1', 'terminalId': 't2', 'sessionId': 's-after', 'state': 'idle'}  # the rc.1 codex task lost its session
        path = self.u1({'claude': None, 'codex': {'id': 'a1', 'terminalId': 't2', 'sessionId': 's-before'}, 'rc1Mcp': self.rc1('list')}, task)
        self.assertEqual(self.rows['U1'], ('FAIL', 'Failed parts: a'))
        row = json.loads(path.read_text())
        self.assertEqual((row['parts'], row['rc1Mcp']), ({'a': False, 'b': None, 'c': None, 'd': None},
                                                         {'error': 'TimeoutError: MCP reply deadline: tools/list'}))

    def test_replies_are_still_recorded(self):
        path = self.u1({'claude': None, 'codex': None, 'rc1Mcp': self.rc1()})
        row = json.loads(path.read_text())
        self.assertEqual((self.rows['U1'][0], row['parts']['d'], row['partial']), ('NOT_RUN', True, ['d']))
        self.assertEqual((sorted(row['rc1Mcp']), row['rc1Mcp']['mentionsOpencode'], row['rc1Mcp']['mentionsPi']),
                         (['lines', 'mentionsOpencode', 'mentionsPi'], True, False))


class FixR4Readme(unittest.TestCase):
    """Round 4 items 1-3 in the README: the cut banner (Ruling 87), §5's reseal case (review 5, R5-M1, the C6 block) and
    the recovery after a WSL restart (N1)."""

    def test_notice_and_recovery_text(self):
        text = harness_readme()
        self.assertIn('"cut": true', text)
        section = text[text.index('## 5. If a run is interrupted'):text.index('## 6. ')]
        reseal = section.index('python3 -B $H/wsl-owned.py reseal --ownership $S7/runs/<run>/ownership-owned-<token>.json')
        self.assertLess(section.index('`resealed`'), reseal)
        self.assertIn('python3 -B $H/wsl-owned.py cleanup --ownership $S7/runs/<run>/ownership-owned-<token>.json', section[reseal:])
        self.assertIn('"fixtureRoot": "absent"', section)
