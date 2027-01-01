"""Read-only residue detection for native children launched from an acceptance checkout."""
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from teardown import worktree_orphans


class WorktreeOrphans(unittest.TestCase):
    def test_only_new_live_same_user_orphan_in_exact_checkout_is_reported(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            proc = root / 'proc'
            proc.mkdir()
            worktree = root / 'candidate'
            worktree.mkdir()
            other = root / 'candidate-extra'
            other.mkdir()
            for pid, parent, start, cwd, state in [
                    (101, 1, 105, worktree, 'S'), (102, 45, 105, worktree, 'S'),
                    (103, 1, 99, worktree, 'S'), (104, 1, 105, other, 'S'),
                    (105, 1, 106, worktree, 'Z')]:
                entry = proc / str(pid)
                entry.mkdir()
                (entry / 'stat').write_text(f"{pid} (possibly secret ) command) {state} {parent} " + '0 ' * 17 + str(start))
                (entry / 'cwd').symlink_to(cwd)
            identity = worktree.stat()
            worktree.rename(root / 'renamed')
            for p in (proc / str(n) / 'cwd' for n in (101, 102, 103, 105)):
                p.unlink()
                p.symlink_to(root / 'renamed')
            (proc / '106').mkdir()  # exits before /proc/<pid>/stat can be read
            result = worktree_orphans(identity, 100, proc)
            self.assertEqual(result['status'], 'FAIL')
            self.assertEqual(result['retainedResources'], ['WSL PID 101 (start tick 105)'])
            with patch('teardown.os.getuid', return_value=os.getuid() + 1):
                self.assertEqual(worktree_orphans(identity, 100, proc)['status'], 'PASS')
            self.assertTrue((proc / '101' / 'stat').exists())

    def test_incomplete_scan_fails_closed(self):
        with tempfile.TemporaryDirectory() as tmp:
            proc = Path(tmp)
            (proc / '100').mkdir()
            with patch('teardown.ORPHAN_SCAN_LIMIT', 0), self.assertRaises(RuntimeError):
                worktree_orphans(proc.stat(), 0, proc)


class WorktreePermissionRace(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        root = Path(folder.name)
        self.proc = root / 'proc'
        self.entry = self.proc / '101'
        self.entry.mkdir(parents=True)
        self.worktree = root / 'candidate'
        self.worktree.mkdir()
        self.identity = self.worktree.stat()
        self.cwd = self.entry / 'cwd'
        self.cwd.symlink_to(self.worktree)
        self.record()

    def record(self, state='S', parent=1, start=105):
        (self.entry / 'stat').write_text(f'101 (private ) command) {state} {parent} ' + '0 ' * 17 + str(start))

    def scan(self):
        return worktree_orphans(self.identity, 100, self.proc)

    def deny_cwd_once(self, change):
        original = Path.stat
        denied = False

        def read(path, *args, **kwargs):
            nonlocal denied
            if path == self.cwd and not denied:
                denied = True
                change()
                raise PermissionError('synthetic denial')
            return original(path, *args, **kwargs)

        with patch.object(Path, 'stat', read):
            result = self.scan()
        self.assertTrue(denied)
        return result

    def test_process_exited_during_denied_cwd_read(self):
        result = self.deny_cwd_once(lambda: self.entry.rename(self.worktree.parent / 'departed'))
        self.assertEqual(result, dict(status='PASS', retainedResources=[]))

    def test_changed_owner_is_checked_before_another_cwd_read(self):
        original = Path.stat
        denied = []

        def read(path, *args, **kwargs):
            if path == self.cwd:
                denied.append(path)
                raise PermissionError('synthetic denial')
            info = original(path, *args, **kwargs)
            if path == self.entry and denied:
                fields = list(info)
                fields[4] = os.getuid() + 1
                return os.stat_result(fields)
            return info

        with patch.object(Path, 'stat', read):
            self.assertEqual(self.scan(), dict(status='PASS', retainedResources=[]))
        self.assertEqual(denied, [self.cwd])

    def test_pid_reuse_is_reported_with_its_new_start_tick(self):
        result = self.deny_cwd_once(lambda: self.record(start=112))
        self.assertEqual(result, dict(status='FAIL', retainedResources=['WSL PID 101 (start tick 112)']))

    def test_denied_process_stat_still_detects_a_live_orphan(self):
        original = Path.read_bytes
        reads = []

        def read(path):
            if path == self.entry / 'stat':
                reads.append(path)
                if len(reads) == 1:
                    raise PermissionError('synthetic denial')
            return original(path)

        with patch.object(Path, 'read_bytes', read):
            self.assertEqual(self.scan(), dict(status='FAIL', retainedResources=['WSL PID 101 (start tick 105)']))
        self.assertEqual(len(reads), 2)

    def test_retry_checks_the_current_cwd_by_device_and_inode(self):
        def moved():
            self.worktree.rename(self.worktree.parent / 'moved')
            self.worktree.mkdir()

        self.assertEqual(self.deny_cwd_once(moved), dict(status='PASS', retainedResources=[]))

    def test_unreadable_cwd_of_a_still_present_candidate_is_not_an_exit(self):
        with self.assertRaisesRegex(RuntimeError, 'could not confirm process state'):
            self.deny_cwd_once(self.cwd.unlink)

    def test_retry_rechecks_the_parent_state_and_original_start_boundary(self):
        for change in (dict(parent=42), dict(state='Z'), dict(start=100)):
            with self.subTest(change=change):
                self.record()
                result = self.deny_cwd_once(lambda: self.record(**change))
                self.assertEqual(result, dict(status='PASS', retainedResources=[]))

    def test_persistent_denial_cannot_certify_cleanup(self):
        original = Path.stat

        def read(path, *args, **kwargs):
            if path == self.cwd:
                raise PermissionError('synthetic denial')
            return original(path, *args, **kwargs)

        with patch.object(Path, 'stat', read), self.assertRaises(PermissionError):
            self.scan()

    def test_retry_does_not_restart_the_ten_second_deadline(self):
        elapsed = [0]
        with patch('teardown.time.monotonic', side_effect=lambda: elapsed[-1]), self.assertRaises(RuntimeError):
            self.deny_cwd_once(lambda: elapsed.append(10))

    def test_deadline_also_covers_the_last_ordinary_read(self):
        original = Path.stat
        clock = [0]
        self.cwd.unlink()
        self.cwd.symlink_to(self.worktree.parent)

        def read(path, *args, **kwargs):
            if path == self.cwd:
                clock[0] = 10
            return original(path, *args, **kwargs)

        with patch.object(Path, 'stat', read), patch('teardown.time.monotonic', side_effect=lambda: clock[0]), \
                self.assertRaisesRegex(RuntimeError, 'exceeded its limit'):
            self.scan()

    def test_deadline_also_covers_the_last_retry(self):
        original = Path.stat
        reads = []

        def read(path, *args, **kwargs):
            if path == self.cwd:
                reads.append(path)
                if len(reads) == 1:
                    raise PermissionError('synthetic denial')
            return original(path, *args, **kwargs)

        with patch.object(Path, 'stat', read), patch('teardown.time.monotonic', side_effect=lambda: 10 if len(reads) == 2 else 0), \
                self.assertRaisesRegex(RuntimeError, 'exceeded its limit'):
            self.scan()
