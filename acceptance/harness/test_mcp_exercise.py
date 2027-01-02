"""Exercise the isolated stdio fixture in a private temporary tree. No subprocess, browser or RPC."""
import importlib.util
import io
import json
import os
from pathlib import Path
import sys
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from test_s7_support import WORKTREE

SOURCE = Path(WORKTREE) / 'crates/api/tests/support/mcp_window.py'
OWNER = 'owned-123456abcdef'
RESULT = 'ui://devbox-demo/result'
STEP = 'ui://devbox-demo/step'
MIME = 'text/html;profile=mcp-app'
STEPS = ('read', 'draft-1', 'call-1', 'call-2', 'draft-3')


def create(path, data, mode=0o600):
    with path.open('xb') as out:
        os.fchmod(out.fileno(), mode)
        out.write(data)


class Exercise(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        base = Path(temp.name).resolve()
        self.root = base / 'repo.git/devbox-verification/s7/runs/87654321-001123ab/mcp-exercise'
        self.root.mkdir(parents=True, mode=0o700)
        self.project = base / ('devbox-s7-fixture-' + OWNER) / 'P-TOOLS'
        self.project.mkdir(parents=True, mode=0o700)
        self.project.parent.chmod(0o700)
        self.script = self.project / 'mcp_window.py'
        create(self.script, SOURCE.read_bytes())
        create(self.root / 'owner', OWNER.encode())
        self.marker = self.project / 'mcp-confirmed-once'
        spec = importlib.util.spec_from_file_location('window_fixture', self.script)
        self.fixture = importlib.util.module_from_spec(spec)
        with patch.object(sys, 'stdin', io.StringIO('')), patch.object(sys, 'dont_write_bytecode', True):
            spec.loader.exec_module(self.fixture)
        # The production fixture only accepts /tmp/devbox-s7-fixture-owned-*/P-TOOLS.
        self.fixture.FIXTURE_PARENT = base
        self.args = ['--exercise', str(self.root)]
        self.clock = 0

    def connect(self):
        session = self.fixture.exercise(self.args)
        result = self.fixture.response('tools/call', {'name': 'show_demo', 'arguments': {}}, session)
        self.assertEqual(result, dict(content=[dict(type='text', text='Demo result')]))
        return session

    def read(self, session, uri=RESULT):
        data = self.fixture.response('resources/read', {'uri': uri}, session)
        [row] = data['contents']
        self.assertEqual(row, dict(uri=uri, mimeType=MIME, text=row['text']))
        self.assertNotIn(str(self.root), row['text'])
        return row['text']

    def open_view(self, session):
        source = self.read(session)
        result = self.fixture.response('resources/list', {}, session)
        self.assertEqual([(r['uri'], r['mimeType']) for r in result['resources']], [(RESULT, MIME), (STEP, MIME)])
        return source

    def wait(self, session, on_pause):
        def advance(seconds):
            self.clock += seconds
            on_pause()
        clock = SimpleNamespace(monotonic=lambda: self.clock, sleep=advance)
        with patch.object(self.fixture, 'time', clock):
            return self.read(session, STEP)

    def signal(self, session, stage, mode=0o644):
        def reply():
            challenge = (self.root / (stage + '.wait')).read_bytes()
            self.assertRegex(challenge, rb'\A[0-9a-f]{32}\Z')
            create(self.root / (stage + '.go'), challenge, mode)
        self.assertEqual(self.wait(session, reply), stage)
        wait = self.root / (stage + '.wait')
        seen = self.root / (stage + '.seen')
        self.assertEqual(seen.read_bytes(), wait.read_bytes())
        for path in (wait, seen):
            self.assertEqual(path.stat().st_mode & 0o7777, 0o600)

    def test_manual_page_and_resource_list_are_unchanged_without_the_switch(self):
        original = SOURCE.read_text().split('HTML = """', 1)[1].split('"""', 1)[0]
        self.assertEqual(self.fixture.response('resources/read', {'uri': RESULT})['contents'][0]['text'], original)
        self.assertNotIn(STEP, original)
        self.assertEqual(self.fixture.response('resources/list', {})['resources'],
                         [dict(uri=RESULT, name='Demo', mimeType=MIME)])
        self.assertIsNone(self.fixture.response('resources/read', {'uri': STEP}))
        self.assertEqual(list(self.root.iterdir()), [self.root / 'owner'])

    def test_two_windows_then_a_new_connection_have_exactly_five_one_use_signals(self):
        first = self.connect()
        html = self.open_view(first)
        self.assertIn(STEP, html)
        self.assertIn('resources/list', html)
        self.assertIn('Declined', html)
        self.assertIn('입력 및 결과 수신', html)
        self.signal(first, 'read')
        self.assertEqual(self.read(first), html)
        self.signal(first, 'draft-1', 0o600)
        self.signal(first, 'call-1')
        self.assertFalse(self.marker.exists())
        self.open_view(first)
        self.signal(first, 'call-2')
        self.assertFalse(self.marker.exists())
        confirmed = self.fixture.response('tools/call', {'name': 'confirm_demo', 'arguments': {'value': 17}}, first)
        self.assertEqual(confirmed['content'], [dict(type='text', text='Confirmed once')])
        self.assertEqual(self.marker.read_bytes(), b'17')
        last = self.connect()
        self.open_view(last)
        self.signal(last, 'draft-3')
        self.assertEqual(len({(self.root / (s + '.seen')).read_bytes() for s in STEPS}), 5)
        self.assertEqual(set(p.name for p in self.root.iterdir()),
                         {'owner'} | {s + '.' + ext for s in STEPS for ext in ('go', 'wait', 'seen')})
        with self.assertRaises(ValueError):
            self.read(last, STEP)
        with self.assertRaises(ValueError):
            self.connect()

    def test_only_the_exact_private_run_below_the_bound_fixture_can_start(self):
        for args in (self.args[:1], ['--unknown', str(self.root)], self.args + ['extra'],
                     ['--exercise', 'mcp-exercise'], ['--exercise', str(self.root) + '/../mcp-exercise'],
                     ['--exercise', str(self.root.parent)], ['--exercise', str(self.root).replace('001123ab', 'BAD')]):
            with self.subTest(args=args), self.assertRaises(ValueError):
                self.fixture.exercise(args)
        self.root.chmod(0o755)
        with self.assertRaises(ValueError):
            self.connect()
        self.root.chmod(0o700)
        owner = self.root / 'owner'
        owner.chmod(0o644)
        with self.assertRaises(ValueError):
            self.connect()
        owner.chmod(0o600)
        for data in (b'owned-123456abcde0', OWNER.encode() + b'\n', b''):
            owner.write_bytes(data)
            with self.assertRaises(ValueError):
                self.connect()
        self.assertEqual(set(self.root.iterdir()), {owner})

    def test_replaced_directory_or_owner_is_not_followed(self):
        session = self.connect()
        self.open_view(session)
        original = self.root.with_name('original')
        self.root.rename(original)
        self.root.symlink_to(original, target_is_directory=True)
        with self.assertRaises(ValueError):
            self.read(session, STEP)
        with self.assertRaises(ValueError):
            self.connect()
        self.assertTrue(self.root.is_symlink())
        self.assertEqual(list(original.iterdir()), [original / 'owner'])

    def test_a_new_owner_with_the_same_bytes_does_not_inherit_authority(self):
        session = self.connect()
        self.open_view(session)
        (self.root / 'owner').rename(self.root.parent / 'prior-owner')
        create(self.root / 'owner', OWNER.encode())
        with self.assertRaises(ValueError):
            self.read(session, STEP)
        self.assertFalse((self.root / 'read.wait').exists())

    def test_listing_a_resource_never_starts_the_exercise_or_authorizes_a_call(self):
        session = self.fixture.exercise(self.args)
        for _ in range(3):
            self.fixture.response('resources/list', {}, session)
        self.assertEqual(list(self.root.iterdir()), [self.root / 'owner'])
        with self.assertRaises(ValueError):
            self.fixture.response('tools/call', {'name': 'confirm_demo', 'arguments': {'value': 17}}, session)
        self.assertFalse(self.marker.exists())

    def test_no_listing_for_this_window_no_signal(self):
        session = self.connect()
        self.fixture.response('resources/list', {}, session)
        self.read(session)
        with self.assertRaises(ValueError):
            self.read(session, STEP)
        self.assertFalse((self.root / 'read.wait').exists())

    def test_read_receipt_and_order_are_required_even_after_a_valid_go(self):
        session = self.connect()
        self.open_view(session)
        self.signal(session, 'read')
        with self.assertRaises(ValueError):
            self.read(session, STEP)
        self.assertFalse((self.root / 'draft-1.wait').exists())
        with self.assertRaises(ValueError):
            self.connect()

    def test_a_timeout_is_terminal_even_if_a_late_matching_signal_arrives(self):
        session = self.connect()
        self.open_view(session)
        with self.assertRaises(ValueError):
            self.wait(session, lambda: None)
        self.assertEqual(self.clock, 30)
        create(self.root / 'read.go', (self.root / 'read.wait').read_bytes())
        with self.assertRaises(ValueError):
            self.read(session, STEP)
        with self.assertRaises(ValueError):
            self.connect()
        self.assertFalse((self.root / 'read.seen').exists())

    def test_unc_writer_can_finish_only_the_same_initially_empty_file(self):
        session = self.connect()
        self.open_view(session)
        go = self.root / 'read.go'
        def write():
            if not go.exists():
                create(go, b'', 0o644)
            else:
                go.write_bytes((self.root / 'read.wait').read_bytes())
        self.assertEqual(self.wait(session, write), 'read')
        self.assertEqual((self.root / 'read.seen').read_bytes(), go.read_bytes())

    def test_replacing_an_empty_signal_with_valid_bytes_still_fails(self):
        session = self.connect()
        self.open_view(session)
        go = self.root / 'read.go'
        def write():
            if not go.exists():
                create(go, b'')
            else:
                go.rename(self.root.parent / 'detached')
                create(go, (self.root / 'read.wait').read_bytes())
        with self.assertRaises(ValueError):
            self.wait(session, write)
        self.assertFalse((self.root / 'read.seen').exists())

    def test_access_beyond_the_approved_files_is_refused_without_overwriting(self):
        for kind in ('symlink', 'hardlink', 'future', 'wrong', 'mode', 'duplicate'):
            with self.subTest(kind=kind):
                session = self.connect()
                self.open_view(session)
                outside = self.root.parent / ('untouched-' + kind)
                go = self.root / 'read.go'
                def write():
                    nonce = (self.root / 'read.wait').read_bytes()
                    create(outside, nonce)
                    if kind == 'symlink':
                        go.symlink_to(outside)
                    elif kind == 'hardlink':
                        go.hardlink_to(outside)
                    elif kind == 'future':
                        create(self.root / 'draft-1.go', nonce)
                    elif kind == 'wrong':
                        create(go, nonce + b'\n')
                    elif kind == 'mode':
                        create(go, nonce, 0o666)
                    else:
                        create(self.root / 'read.seen', b'original')
                with self.assertRaises(ValueError):
                    self.wait(session, write)
                self.assertEqual(outside.read_bytes(), (self.root / 'read.wait').read_bytes())
                seen = self.root / 'read.seen'
                if kind == 'duplicate':
                    self.assertEqual(seen.read_bytes(), b'original')
                else:
                    self.assertFalse(seen.exists())
                # Keep each interrupted evidence directory intact until temporary-tree cleanup.
                self.root.rename(self.root.parent / ('interrupted-' + kind))
                self.root.mkdir(mode=0o700)
                create(self.root / 'owner', OWNER.encode())

    def test_the_previous_signal_is_still_pinned_after_it_was_consumed(self):
        session = self.connect()
        self.open_view(session)
        self.signal(session, 'read')
        self.read(session)
        old = self.root / 'read.seen'
        old.rename(self.root.parent / 'original-receipt')
        create(old, (self.root / 'read.wait').read_bytes())
        with self.assertRaises(ValueError):
            self.read(session, STEP)
        self.assertFalse((self.root / 'draft-1.wait').exists())

    def test_only_one_rpc_id_and_method_can_identify_an_exercise_request(self):
        first = '{"jsonrpc":"2.0","id":1,"method":"resources/list","params":{}}\n'
        for bad in (first + first, first.replace('"id":1', '"id":2,"id":1'),
                    first.replace('"method"', '"method":"tools/call","method"'),
                    first.replace('"id":1', '"id":true'), first.replace('"id":1', '"id":"private"')):
            with self.subTest(data=bad), patch.object(sys, 'stdin', io.StringIO(bad)), \
                    patch.object(sys, 'stdout', io.StringIO()) as output, self.assertRaises(ValueError):
                self.fixture.serve(self.fixture.exercise(self.args))
            self.assertEqual(len(output.getvalue().splitlines()), int(bad == first + first))
            self.assertNotIn('private', output.getvalue())
        self.assertFalse(self.marker.exists())

    def test_no_step_is_repeated_if_the_stdio_receipt_is_lost(self):
        session = self.connect()
        self.open_view(session)
        line = json.dumps(dict(jsonrpc='2.0', id=3, method='resources/read', params={'uri': STEP}))
        wait = self.root / 'read.wait'
        go = self.root / 'read.go'
        fake = SimpleNamespace(monotonic=lambda: 1, sleep=lambda _: create(go, wait.read_bytes()))
        output = SimpleNamespace(write=lambda _: (_ for _ in ()).throw(BrokenPipeError()))
        with patch.object(sys, 'stdin', io.StringIO(line)), patch.object(sys, 'stdout', output), \
                patch.object(self.fixture, 'time', fake), self.assertRaises(BrokenPipeError):
            self.fixture.serve(session)
        self.assertEqual((self.root / 'read.seen').read_bytes(), wait.read_bytes())
        with self.assertRaises(ValueError):
            self.connect()
        self.assertFalse((self.root / 'draft-1.wait').exists())

    def test_a_reused_challenge_cannot_even_publish_the_next_wait_file(self):
        session = self.connect()
        self.open_view(session)
        self.signal(session, 'read')
        self.read(session)
        previous = (self.root / 'read.wait').read_text()
        with patch.object(self.fixture.secrets, 'token_hex', return_value=previous), self.assertRaises(ValueError):
            self.wait(session, lambda: self.fail('A duplicate challenge must not be exposed'))
        self.assertFalse((self.root / 'draft-1.wait').exists())

    def test_completed_signals_without_a_real_marker_do_not_start_the_last_window(self):
        session = self.connect()
        self.open_view(session)
        self.signal(session, 'read')
        self.read(session)
        self.signal(session, 'draft-1')
        self.signal(session, 'call-1')
        self.open_view(session)
        self.signal(session, 'call-2')
        with self.assertRaises(ValueError):
            self.connect()
        with self.assertRaises(ValueError):
            self.fixture.response('tools/call', {'name': 'confirm_demo', 'arguments': {'value': 17.0}}, session)
        with self.assertRaises(ValueError):
            self.fixture.response('tools/call', {'name': 'confirm_demo', 'arguments': {'value': 17}}, session)
        self.assertFalse(self.marker.exists())
        self.assertFalse((self.root / 'draft-3.wait').exists())
