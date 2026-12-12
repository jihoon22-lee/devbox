"""W1-H uses only the exact owned holder and its durable release proof. No Windows calls."""
import json
import tempfile
import unittest
from pathlib import Path
from unittest.mock import Mock, patch

import common
import w1_windows
from test_s7_support import Fake
from test_s7_update_fakes import DrivenClock


class HolderStop(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.directory = Path(temp.name)
        self.clock = DrivenClock()
        self.nonce = 'b' * 32
        self.root = 'C:\\dev\\devbox-s7-accept-owned-123456789abc'
        self.directory_win = self.root + '\\.devbox-v1\\owner\\project\\main'
        self.assigned = common.assigned_receipt(self.nonce, 111, '123', 'S-1-5-5', 3, 'ours')
        self.holder = dict(pid=222, creationTime='456', sid='S-1-5-5', sessionId=3, nonce=self.nonce)
        self.write('a' * 32, 'assigned.json', common.assigned_receipt('a' * 32, 999, '987', 'S-1-5-5', 3, 'earlier'))
        self.write('a' * 32, 'closed.json', {})
        self.write(self.nonce, 'assigned.json', self.assigned)
        self.write(self.nonce, 'holder-ready', self.holder)
        self.stop = Mock(return_value={'result': 'stopped'})
        self.w1 = w1_windows.W1(None, lambda: {'windowsRoot': self.root}, None, self.directory,
                               Fake(stop_exact=self.stop), {}, None, None, self.clock)
        self.w1.start = lambda _: {'runId': 'ours', 'sent': self.clock.monotonic()}
        self.w1.detail = lambda _: {'id': 'ours', 'attemptId': 's7-owned-attempt', 'defId': 's7w1h', 'state': 'exited',
                                    'windows': {'directory': self.directory_win + '\\files'}}
        self.w1.finish = Mock()
        self.watch = w1_windows.ControlWatch(self.directory, self.clock)
        self.watch.stop.set()
        self.watch.sample()
        self.watch.assigned = dict(sorted(self.watch.assigned.items()))
        self.w1.watch = lambda _: self.watch
        self.phase = 'committed'
        self.sampler = Mock(rows=[], result=Mock(return_value={'rows': []}))

    def write(self, nonce, kind, body):
        (self.directory / (nonce + '.' + kind)).write_text(json.dumps(body))

    def run_h(self, close=True, owned=True):
        if close:
            self.clock.events.append((self.clock.now + 0.4, lambda: setattr(self, 'phase', 'closed')))
        with patch.object(w1_windows, 'ConsoleSampler', return_value=self.sampler), \
                patch.object(w1_windows, 'spaced', return_value=(True, [])), \
                patch.object(w1_windows, 'accept_db', return_value='db'), \
                patch.object(w1_windows, 'read_phase', side_effect=lambda db, n: self.phase if n == self.nonce else 'closed'), \
                patch.object(w1_windows, 'holder_process_matches', return_value=owned, create=True), \
                patch.object(w1_windows, 'control_dir', return_value=self.directory):
            self.w1.h()
        self.sampler.result.assert_called_once()
        return self.w1.finish.call_args.args[1:3]

    def test_only_the_requested_holder_is_stopped_then_its_closed_phase_is_observed(self):
        status, row = self.run_h()
        self.stop.assert_called_once_with('w1-holder', 222, '456')
        self.assertEqual(status, 'PASS')
        self.assertGreaterEqual(row['releaseSeconds'], 0.4)

    def test_an_unrelated_closed_file_does_not_release_this_attempt(self):
        status, row = self.run_h(close=False)
        self.assertEqual(status, 'FAIL')
        self.assertIsNone(row['releaseSeconds'])

    def test_duplicate_nonce_for_run_is_ambiguous(self):
        nonce = 'e' * 32
        self.write(nonce, 'assigned.json', common.assigned_receipt(nonce, 333, '777', 'S-1-5-5', 3, 'ours'))
        self.assertEqual(self.run_h()[0], 'FAIL')
        self.stop.assert_not_called()

    def test_marker_identity_must_match_the_assignment_and_be_distinct(self):
        for change in [dict(nonce='a'*32), dict(sid='S-1-5-4'), dict(sessionId=2), dict(pid=111),
                       dict(pid=True), dict(creationTime='0'), dict(creationTime='1;2')]:
            with self.subTest(change=change):
                self.sampler.reset_mock()
                self.write(self.nonce, 'holder-ready', dict(self.holder, **change))
                self.assertEqual(self.run_h()[0], 'FAIL')
                self.stop.assert_not_called()

    def test_deny_marker_is_never_a_release(self):
        self.write(self.nonce, 'closed.json', {})
        self.assertEqual(self.run_h()[0], 'FAIL')
        self.stop.assert_not_called()

    def test_wrong_live_process_is_never_stopped(self):
        self.assertEqual(self.run_h(owned=False)[0], 'FAIL')
        self.stop.assert_not_called()

    def test_uncommitted_attempt_is_never_stopped(self):
        self.phase = 'revoked'
        self.assertEqual(self.run_h()[0], 'FAIL')
        self.stop.assert_not_called()

    def test_unconfirmed_stop_does_not_pass(self):
        self.stop.return_value = {'result': 'absent'}
        self.assertEqual(self.run_h()[0], 'FAIL')

    def test_attempt_mismatch_and_linked_holder_proof_stay_untrusted(self):
        self.assertIsNone(w1_windows.holder_proof(self.directory, 'ours', 'another-attempt'))
        marker = self.directory / (self.nonce + '.holder-ready')
        moved = self.directory / 'other'
        marker.rename(moved)
        marker.symlink_to(moved)
        self.assertEqual(self.run_h()[0], 'FAIL')
        self.stop.assert_not_called()

    def test_live_check_binds_the_bootstrap_parent_and_encoded_private_paths(self):
        import base64
        control = self.directory_win + '\\control'
        with patch.object(w1_windows, 'ps_command', return_value={'matches': False}) as command:
            self.assertFalse(w1_windows.holder_process_matches(self.holder, self.assigned, control))
        script = command.call_args.args[0]
        self.assertIn("ProcessId=222", script)
        self.assertIn("ParentProcessId -eq 111", script)
        self.assertIn("SessionId -eq 3", script)
        for suffix in ('.holder-ready', '.emptied.json'):
            path = control + '\\' + self.nonce + suffix
            self.assertIn(base64.b64encode(path.encode()).decode('ascii'), script)
        self.assertNotIn(control, script)
