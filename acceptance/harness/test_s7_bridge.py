"""A Windows call whose interop bridge never opened is repeated, and every repeat is recorded. Fake run and pause only:
nothing here starts PowerShell or waits."""
from pathlib import Path
from unittest.mock import patch
import common
import driver
import driver_cleanup
import evidence
import json
import os
import subprocess
import sys
import tempfile
import unittest
import validate
from test_s7_support import BASE, Fake

LINE = '<3>WSL (2724088 - ) ERROR: UtilAcceptVsock:273: accept4 failed 110\n'
NATIVE = ("[Console]::OutputEncoding=New-Object Text.UTF8Encoding; & ([ScriptBlock]::Create([IO.File]::ReadAllText('\\\\wsl\\it''s\\native-lifecycle.ps1'))) "
          "-Action 'stop-owned' -Ownership 'C:\\private\\ownership.json'")
ARGV = [common.PS, '-NoProfile', '-NonInteractive', '-Command', NATIVE]


def done(code=0, out=b'ok', err=b''):
    return subprocess.CompletedProcess([], code, out, err)


def lost():
    return done(1, b'', LINE.encode())


def answers(*results):
    """A fake run that gives `results` in order; `calls` counts the starts."""
    queue, calls = list(results), []

    def run(argv, **kwargs):
        calls.append(argv)
        value = queue.pop(0)
        if isinstance(value, BaseException):
            raise value
        return value
    run.calls = calls
    return run


class Isolated(unittest.TestCase):
    def setUp(self):
        environment = patch.dict(os.environ)
        environment.start()
        self.addCleanup(environment.stop)
        os.environ.pop('S7_BRIDGE_LOG', None)
        common.BRIDGE_REPEATS.clear()
        self.addCleanup(common.BRIDGE_REPEATS.clear)
        self.pauses = []


class Repeat(Isolated):
    def call(self, run, argv=ARGV):
        return common.run_checked(argv, timeout=5, run=run, pause=self.pauses.append)

    def test_two_failures_then_the_answer(self):
        good = done()
        self.assertIs(self.call(answers(lost(), lost(), good)), good)
        self.assertEqual(self.pauses, [2, 4])
        self.assertEqual([(r['script'], r['action'], r['attempt']) for r in common.BRIDGE_REPEATS],
                         [('native-lifecycle.ps1', 'stop-owned', 1), ('native-lifecycle.ps1', 'stop-owned', 2)])
        self.assertEqual(set(common.BRIDGE_REPEATS[0]), {'utc', 'script', 'action', 'attempt'})
        self.assertRegex(common.BRIDGE_REPEATS[0]['utc'], r'^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{6}\+00:00$')
        self.assertNotIn('private', json.dumps(common.BRIDGE_REPEATS))

    def test_an_inline_script_records_no_name(self):
        self.call(answers(lost(), done()), [common.PS, '-Command', "Get-Item -Action 'x'"])
        self.assertEqual((common.BRIDGE_REPEATS[0]['script'], common.BRIDGE_REPEATS[0]['action']), (None, None))

    def test_six_failures_end_as_before(self):
        run = answers(*[lost() for _ in range(6)])
        with self.assertRaises(common.CommandFailed) as caught:
            self.call(run)
        self.assertEqual((caught.exception.returncode, len(run.calls), self.pauses), (1, 6, [2, 4, 8, 8, 8]))
        self.assertEqual([r['attempt'] for r in common.BRIDGE_REPEATS], [1, 2, 3, 4, 5])

    def test_text_is_recognised_and_empty_lines_are_ignored(self):
        self.call(answers(done(1, '', '\n' + LINE + LINE + '\n'), done(0, '{}', '')))
        self.assertEqual(self.pauses, [2])

    def test_anything_else_is_not_repeated(self):
        other = b'Get-Item : not found\n'
        for name, result, argv in (('stdout', done(1, b'x', LINE.encode()), ARGV), ('newline on stdout', done(1, b'\n', LINE.encode()), ARGV),
                                   ('another line', done(1, b'', LINE.encode() + other), ARGV), ('another error', done(1, b'', other), ARGV),
                                   ('the line inside a longer one', done(1, b'', b'said ' + LINE.encode()), ARGV),
                                   ('no line', done(1, b'', b'\n'), ARGV), ('exit 2', done(2, b'', LINE.encode()), ARGV),
                                   ('python3', lost(), ['python3', '-B', 'x.py']), ('timeout', subprocess.TimeoutExpired(ARGV, 5, stderr=LINE.encode()), ARGV),
                                   ('another errno', done(1, b'', LINE.encode().replace(b'failed 110', b'failed 24')), ARGV),
                                   ('a longer errno', done(1, b'', LINE.encode().replace(b'failed 110', b'failed 1100')), ARGV),
                                   ('stdout not captured', done(1, None, LINE.encode()), ARGV)):
            with self.subTest(name):
                run = answers(result, done())
                with self.assertRaises(common.CommandFailed):
                    self.call(run, argv)
                self.assertEqual((len(run.calls), self.pauses, common.BRIDGE_REPEATS), (1, [], []))


class Probe(Isolated):
    def probe(self, run, **kwargs):
        return common.interop_probe(run=run, pause=self.pauses.append, **kwargs)

    def test_one_failure_then_the_answer_passes(self):
        self.assertEqual(self.probe(answers(lost(), done(0, b'', b''))), {'status': 'PASS', 'exit': 0})
        self.assertEqual((self.pauses, len(common.BRIDGE_REPEATS)), ([2], 1))

    def test_a_broken_bridge_is_still_unavailable(self):
        run = answers(*[lost() for _ in range(6)])
        with self.assertRaisesRegex(evidence.Unavailable, r'exit 1, UtilAcceptVsock lines 1'):
            self.probe(run)
        self.assertEqual((len(run.calls), len(common.BRIDGE_REPEATS)), (6, 5))

    def test_another_failure_is_not_repeated(self):
        for result in (done(1, b'', b'Access is denied\n'), done(0, b'', LINE.encode())):
            run = answers(result, done(0, b'', b''))
            with self.assertRaises(evidence.Unavailable):
                self.probe(run)
            self.assertEqual((len(run.calls), self.pauses, common.BRIDGE_REPEATS), (1, [], []))

    def test_the_given_powershell_is_the_one_repeated(self):
        run = answers(lost(), done(0, b'', b''))
        self.probe(run, ps='/fake/powershell.exe')
        self.assertEqual([argv[0] for argv in run.calls], ['/fake/powershell.exe'] * 2)


class ParserPath(Isolated):
    def parse(self, *results):
        queue = answers(*results)

        def run(argv, **kwargs):
            return subprocess.CompletedProcess(argv, 0, 'C:\\h\\native.ps1\n', '') if argv[0] == 'wslpath' else queue(argv, **kwargs)
        with patch.object(subprocess, 'run', run), patch.object(common.time, 'sleep', self.pauses.append):
            validate.powershell_parse([Path('native.ps1')])

    def test_repeated_and_recorded(self):
        self.parse(done(1, '', LINE), done(0, '', ''))
        self.assertEqual((self.pauses, len(common.BRIDGE_REPEATS)), ([2], 1))

    def test_errors_stay_as_they_were(self):
        with self.assertRaisesRegex(ValueError, '^native.ps1: Unexpected brace$'):
            self.parse(done(1, '', 'Unexpected brace\n'))
        with self.assertRaises(subprocess.TimeoutExpired):
            self.parse(subprocess.TimeoutExpired([common.PS], 60))


class DriverResult(Isolated):
    def session(self, root):
        args = Fake(flow='fresh', cases=['A1'], candidate_sha='a' * 40, worktree=str(BASE), windows_local='/mnt/x')
        ctx = {'answers': {}, 'binding': {}, 'sides': {'candidate': {}}}
        with patch.object(driver, 'initial', lambda *a: {'cases': {name: {'reason': ''} for name in driver.FLOWS['fresh']}}):
            return driver.Session(args, ctx, 1, root)

    def result(self, session):
        return json.loads((session.evidence / 'driver-result.json').read_text())

    def test_empty_list_when_nothing_was_repeated(self):
        with tempfile.TemporaryDirectory() as tmp:
            session = self.session(tmp)
            session.save()
            self.assertEqual(self.result(session)['bridgeRepeats'], [])

    def test_a_repeat_during_cleanup_is_in_the_file_teardown_writes(self):
        with tempfile.TemporaryDirectory() as tmp:
            session = self.session(tmp)
            session.save()
            session.before['wsl'], session.flow_name = {}, 'wsl-fresh'

            def finalize(outcome, context, before, operations, save):
                common.run_checked(ARGV, timeout=5, run=answers(lost(), done()), pause=self.pauses.append)
                save('driver-result', outcome)
            with patch.object(driver_cleanup, 'finalize', finalize), patch.object(driver_cleanup.SessionCleanup, 'after_teardown', lambda *a: None):
                session.teardown()
            self.assertEqual([r['action'] for r in self.result(session)['bridgeRepeats']], ['stop-owned'])

    def test_a_child_process_repeat_is_collected_once(self):
        """validate.py, g1 and g2 are children of the driver: their calls never reach its memory."""
        child = ('import common, subprocess\n'
                 'results = [subprocess.CompletedProcess([], 1, b"", %r), subprocess.CompletedProcess([], 0, b"", b"")]\n'
                 'common.run_checked([common.PS, "-Command", "x"], timeout=5, run=lambda a, **k: results.pop(0), pause=lambda s: None)\n') % LINE.encode()
        with tempfile.TemporaryDirectory() as tmp:
            session = self.session(tmp)
            subprocess.run([sys.executable, '-B', '-c', child], cwd=BASE, check=True, timeout=30)
            common.run_checked(ARGV, timeout=5, run=answers(lost(), done()), pause=self.pauses.append)
            session.save()
            session.save()
            self.assertEqual(sorted(str(r['action']) for r in self.result(session)['bridgeRepeats']), ['None', 'stop-owned'])

    def test_an_unreadable_log_never_stops_a_save_or_a_repeat(self):
        with tempfile.TemporaryDirectory() as tmp:
            session = self.session(tmp)
            log = session.evidence / 'bridge-repeats.jsonl'
            common.run_checked(ARGV, timeout=5, run=answers(lost(), done()), pause=self.pauses.append)
            with open(log, 'ab') as stream:
                stream.write(b'{"half\n\xff\n5\n')
            session.save()
            self.assertEqual((len(self.result(session)['bridgeRepeats']), self.result(session)['bridgeLogError']), (1, '3 unreadable lines'))
            log.unlink()
            log.mkdir()  # neither writable nor readable as a file
            common.run_checked(ARGV, timeout=5, run=answers(lost(), done()), pause=self.pauses.append)
            session.save()
            self.assertEqual(len(self.result(session)['bridgeRepeats']), 2)
            self.assertEqual(self.result(session)['bridgeLogError'], 'IsADirectoryError')


if __name__ == '__main__':
    unittest.main()
