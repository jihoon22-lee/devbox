import hashlib
import os
from pathlib import Path
import tempfile
import time
import unittest
from unittest.mock import patch

from mcp_requests import Exercise, REQUESTS, OBSERVED, PROOF
from test_s7_support import C_SHA
import view_fixture


class Requests(unittest.TestCase):
    def test_only_the_pinned_server_file_has_the_higher_limit(self):
        with tempfile.TemporaryDirectory() as name:
            root = Path(name).resolve()
            server = root / view_fixture.MCP_SOURCE
            server.parent.mkdir(parents=True)
            for size in (32768, 32769):
                data = b'a' * size
                server.write_bytes(data)
                with patch.object(view_fixture, 'MCP_SHA256', hashlib.sha256(data).hexdigest()), \
                        patch.object(view_fixture, 'git', return_value=data):
                    if size > 32768:
                        with self.assertRaises(ValueError):
                            view_fixture.mcp_source(root, C_SHA)
                    else:
                        self.assertEqual(view_fixture.mcp_source(root, C_SHA), data.decode())

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        self.ledger = Exercise(self.root, 'owned-123456abcdef')
        self.path = self.ledger.directory
        self.all = dict.fromkeys(('result', 'isolated', 'returned', 'chat', *OBSERVED), True)

    def send(self, index, suffixes=PROOF):
        for suffix in suffixes:
            p = self.path / (REQUESTS[index] + '.' + suffix)
            with p.open('xb') as stream:
                os.fchmod(stream.fileno(), 0o644 if suffix == 'go' else 0o600)
                stream.write(('%032x' % (index+1)).encode())

    def test_distinct_ordered_prefix_and_no_future_requests(self):
        self.send(0)
        self.send(1)
        flags = dict.fromkeys(self.all, False)
        flags.update(result=True, isolated=True, resource=True, draftDenied=True)
        self.assertEqual(self.ledger.verify(flags), ['read', 'draft-1'])
        self.send(2)
        self.send(3)
        with self.assertRaises(ValueError):
            self.ledger.verify(flags)
        self.send(4)
        self.assertEqual(self.ledger.verify(self.all), list(REQUESTS))

    def test_first_release_needs_the_live_view_but_a_wait_can_arrive_early(self):
        self.send(0)
        flags = dict.fromkeys(self.all, False)
        flags['result'] = True
        with self.assertRaises(ValueError):
            self.ledger.verify(flags)
        (self.path / 'read.seen').unlink()
        (self.path / 'read.go').unlink()
        self.assertEqual(self.ledger.verify(flags), [])

    def test_next_wait_can_precede_read_status_but_no_release_can(self):
        self.send(0)
        self.send(1)
        flags = dict.fromkeys(self.all, False)
        flags.update(result=True, isolated=True)
        with self.assertRaises(ValueError):
            self.ledger.verify(flags)
        (self.path / 'draft-1.seen').unlink()
        (self.path / 'draft-1.go').unlink()
        self.assertEqual(self.ledger.verify(flags), ['read'])

    def test_final_draft_can_wait_during_opening_but_not_reconnection(self):
        for i in range(4):
            self.send(i)
        flags = dict(self.all, draftAdded=False)
        self.send(4, ('wait',))
        with self.assertRaisesRegex(ValueError, 'Requested before the last view was opened'):
            self.ledger.verify(flags, reconnecting=True)
        self.assertEqual(self.ledger.verify(flags, opening=True), ['read', 'draft-1', 'call-1', 'call-2'])
        self.send(4, ('go',))
        with self.assertRaisesRegex(ValueError, 'Released before the browser was verified'):
            self.ledger.verify(flags, opening=True)

    def test_rewriting_the_same_bytes_after_the_last_observation_is_not_the_original_sequence(self):
        for i in range(5):
            self.send(i)
        path = self.path / 'call-1.go'
        last = (self.path / 'draft-3.seen').stat().st_ctime_ns
        deadline = time.monotonic() + 2
        while path.stat().st_ctime_ns <= last:
            self.assertLess(time.monotonic(), deadline)
            time.sleep(0.01)
            path.write_bytes(path.read_bytes())
        with self.assertRaises(ValueError):
            self.ledger.verify(self.all)

    def test_filling_a_gap_late_cannot_validate_an_out_of_order_signal(self):
        for i in (0, 1, 3):
            self.send(i)
        with self.assertRaises(ValueError):
            self.ledger.verify(self.all)
        time.sleep(0.03)
        self.send(2)
        self.send(4)
        with self.assertRaises(ValueError):
            self.ledger.verify(self.all)

    def test_repeated_challenge_or_mismatched_response_is_rejected(self):
        for i in range(5):
            self.send(i)
        for suffix in PROOF:
            (self.path / ('call-2.' + suffix)).write_bytes((self.path / 'call-1.go').read_bytes())
            with self.assertRaises(ValueError):
                self.ledger.verify(self.all)

    def test_recreated_directory_cannot_inherit_evidence(self):
        for i in range(5):
            self.send(i)
        new = self.root / 'moved'
        self.path.rename(new)
        self.path.mkdir(mode=0o700)
        for item in new.iterdir():
            item.rename(self.path / item.name)
        with self.assertRaises(ValueError):
            self.ledger.verify(self.all)

    def test_no_links_wrong_file_modes_or_unrelated_files(self):
        for i in range(5):
            self.send(i)
        gone = self.path / 'read.go'
        target = self.root / 'retained'
        gone.rename(target)
        gone.symlink_to(target)
        with self.assertRaises((OSError, ValueError)):
            self.ledger.verify(self.all)
        gone.unlink()
        os.link(target, gone)
        with self.assertRaises(ValueError):
            self.ledger.verify(self.all)
        target.unlink()
        gone.chmod(0o666)
        with self.assertRaises(ValueError):
            self.ledger.verify(self.all)
        gone.chmod(0o600)
        (self.path / 'extra').touch()
        with self.assertRaises(ValueError):
            self.ledger.verify(self.all)
        self.assertTrue(gone.is_file())
