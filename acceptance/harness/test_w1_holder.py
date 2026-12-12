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
        self.directory = Path(temp.name) / 'control'
        self.directory.mkdir()
        (self.directory.parent / 'files').mkdir()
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
        self.child = self.directory.parent / 'files' / ('.s7w1h-' + self.nonce + '.json')
        self.child.write_text(json.dumps(dict(nonce=self.nonce, pid=444, creationTime='567', parent=111)))
        self.child_states = Mock(side_effect=[{'child': 'alive'}] + [{'child': 'exited:0'}] * 2)
        self.stop = Mock(return_value={'result': 'stopped'})
        self.probes = Mock(return_value={'probes': [{'pid': 123, 'creation': str(11_000_000 + i * 600_000_000)} for i in range(3)], 'samples': 500})
        self.w1 = w1_windows.W1(None, lambda: {'windowsRoot': self.root}, None, self.directory,
                               Fake(stop_exact=self.stop, console_windows=self.probes), {}, None, None, self.clock)
        self.w1.start = lambda _: {'runId': 'ours', 'sent': self.clock.monotonic()}
        self.w1.detail = lambda _: {'id': 'ours', 'attemptId': 's7-owned-attempt', 'defId': 's7w1h', 'state': 'exited', 'exit': {'code': 0},
                                    'windows': {'directory': self.directory_win + '\\files'}}
        self.w1.finish = Mock()
        self.watch = w1_windows.ControlWatch(self.directory, self.clock)
        self.watch.stop.set()
        self.watch.sample()
        self.watch.assigned = dict(sorted(self.watch.assigned.items()))
        self.w1.watch = lambda _: self.watch
        self.phase = 'committed'
        self.sealed = Mock(return_value=True)

    def write(self, nonce, kind, body):
        (self.directory / (nonce + '.' + kind)).write_text(json.dumps(body))

    def run_h(self, close=True, owned=True):
        if close:
            self.clock.events.append((self.clock.now + 0.4, lambda: setattr(self, 'phase', 'closed')))
        with patch.object(w1_windows, 'held_attempt', self.sealed), \
                patch.object(w1_windows, 'identity_states', self.child_states, create=True), \
                patch.object(w1_windows, 'accept_db', return_value='db'), \
                patch.object(w1_windows, 'read_phase', side_effect=lambda db, n: self.phase if n == self.nonce else 'closed'), \
                patch.object(w1_windows, 'holder_process_matches', return_value=owned, create=True), \
                patch.object(w1_windows, 'control_dir', return_value=self.directory):
            self.w1.h()
        return self.w1.finish.call_args.args[1:3]

    def test_only_the_requested_holder_is_stopped_then_its_closed_phase_is_observed(self):
        status, row = self.run_h()
        self.stop.assert_called_once_with('w1-holder', 222, '456')
        self.assertEqual(status, 'PASS')
        self.assertGreaterEqual(row['releaseSeconds'], 0.4)

    def test_unconfirmed_child_exit_never_passes_or_forces_a_second_stop(self):
        self.child_states.side_effect = None
        self.child_states.return_value = {'child': 'alive'}
        self.assertEqual(self.run_h()[0], 'FAIL')
        self.stop.assert_called_once_with('w1-holder', 222, '456')

    def test_bad_child_identity_prevents_stop(self):
        self.child.write_text(json.dumps(dict(nonce=self.nonce, pid=222, creationTime='567', parent=111)))
        self.assertEqual(self.run_h()[0], 'FAIL')
        self.stop.assert_not_called()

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

    def test_sampling_requires_one_sealed_attempt_before_and_after(self):
        self.sealed.side_effect = [False, False, True, False]
        self.assertEqual(self.run_h(close=False)[0], 'FAIL')
        self.probes.assert_called_once()
        self.stop.assert_not_called()

    def test_sampling_rejects_an_unsealed_run(self):
        self.sealed.return_value = False
        self.assertEqual(self.run_h(close=False)[0], 'FAIL')
        self.probes.assert_not_called()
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


class ProbeWatch(unittest.TestCase):
    def test_probe_marker_matches_the_candidate_probe_but_never_its_bootstrap(self):
        from driver_support import probe_marker
        source = Path(__file__).resolve().parents[2] / 'crates/protocol/src/windows'
        if not source.is_dir():
            from test_s7_support import WORKTREE
            source = Path(WORKTREE) / 'crates/protocol/src/windows'
        native = (source / 'native.ps1').read_text()
        script = native + '\n' + (source / 'probe.ps1').read_text()
        marker = probe_marker(script)
        self.assertIn(marker, script)
        self.assertNotIn(marker, native + (source / 'bootstrap.ps1').read_text())
        self.assertIn('[DevboxObservation]::Observe(', marker)

    def test_detached_orphan_expires_with_its_own_holder_or_timeout(self):
        import fixture
        command = next(text for _, name, text in fixture.W1_TASKS if name == 's7w1h')
        self.assertIn('Start-Process', command)
        self.assertIn('holderReadyPath', command)
        self.assertIn('WaitForExit(300000)', command)
        self.assertIn('WindowStyle Hidden', command)
        for option in ['-Redirect', '-NoNewWindow', 'Stop-Process']:
            self.assertNotIn(option, command)

    def test_sampler_excludes_itself_and_keeps_only_the_probe_identity(self):
        script = (Path(__file__).parent / 'native-observe.ps1').read_text()
        block = script.split("if ($Action -eq 'console-windows')", 1)[1].split('# fingerprint:', 1)[0]
        self.assertIn('ProcessId <> $PID', block)
        self.assertIn("Name = 'powershell.exe'", block)
        self.assertIn('WatchSeconds -gt 240', block)
        self.assertIn('Contains($ProbeMarker)', block)
        self.assertIn('CreationDate.ToFileTimeUtc()', block)
        self.assertNotIn('Add-Type', block)
        self.assertNotIn('CommandLine', block.split('ConvertTo-Json', 1)[0].split('@{probes=')[-1])

    def test_cadence_uses_distinct_process_creation_times(self):
        rows = [{'pid': 100, 'creation': '12340000'}, {'pid': 100, 'creation': '12340000'},
                {'pid': 100, 'creation': '612340000'}, {'pid': 101, 'creation': '1212340000'}]
        self.assertEqual(w1_windows.spaced(w1_windows.probe_starts(rows)), (True, [60.0, 60.0]))
        self.assertFalse(w1_windows.spaced(w1_windows.probe_starts(rows[:-1]))[0])
        rows[2]['creation'] = '212340000'
        self.assertFalse(w1_windows.spaced(w1_windows.probe_starts(rows))[0])

    def test_probe_window_requires_exclusive_sealed_reader_for_this_attempt(self):
        from test_s7_update_fakes import make_attempts
        import contextlib
        with tempfile.TemporaryDirectory() as tmp:
            db = Path(tmp) / 'db'
            with contextlib.closing(make_attempts(db, [('n', 'committed'), ('old', 'closed')])) as writer:
                writer.execute('CREATE TABLE runtime_windows_readers (launch_id TEXT, run_id TEXT, state TEXT)')
                writer.executemany('INSERT INTO runtime_windows_readers VALUES (?,?,?)',
                                   [('l-n', 'run', 'sealed'), ('l-old', 'earlier', 'sealed')])
                writer.commit()
                self.assertTrue(w1_windows.held_attempt(db, 'run', 'a-n', 'n'))
                self.assertFalse(w1_windows.held_attempt(db, 'run', 'wrong', 'n'))
                writer.execute("UPDATE runtime_windows_attempts SET phase='committed' WHERE nonce='old'")
                writer.commit()
                self.assertFalse(w1_windows.held_attempt(db, 'run', 'a-n', 'n'))

    def test_service_commands_never_leave_a_nested_shell_using_the_workspace(self):
        import fixture
        first = next(text for _, name, text in fixture.W1_TASKS if name == 's7w1e')
        self.assertNotEqual(first, fixture.W1_EDITED_SERVICE)
        for command in [first, fixture.W1_EDITED_SERVICE]:
            self.assertIn('[Environment]::CurrentDirectory=[Environment]::SystemDirectory', command)
            self.assertNotIn('powershell', command.lower())
            self.assertNotIn('Start-Process', command)
            self.assertRegex(command, r'Start-Sleep -Seconds [1-5][0-9]$')

    def test_all_owned_service_copies_must_release(self):
        import contextlib
        import sqlite3
        with tempfile.TemporaryDirectory() as tmp:
            db = Path(tmp) / 'db'
            with contextlib.closing(sqlite3.connect(db)) as writer:
                writer.execute('CREATE TABLE runtime_windows_readers (run_id TEXT, state TEXT)')
                writer.executemany('INSERT INTO runtime_windows_readers VALUES (?,?)', [('r1', 'closed'), ('r2', 'sealed')])
                writer.commit()
                self.assertFalse(w1_windows.service_copies_closed(db, ['r1', 'r2']))
                self.assertFalse(w1_windows.service_copies_closed(db, ['r1', 'missing']))
                self.assertTrue(w1_windows.service_copies_closed(db, ['r1']))
                writer.execute("UPDATE runtime_windows_readers SET state='closed'")
                writer.commit()
                self.assertTrue(w1_windows.service_copies_closed(db, ['r1', 'r2']))
