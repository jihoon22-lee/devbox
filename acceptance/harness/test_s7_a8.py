from pathlib import Path
from unittest.mock import patch
import a8_decision
import a8_window
import common
import driver
import evidence
import inspect
import json
import os
import shutil
import tempfile
import time
import unittest
import validate
from test_s7_a8_fakes import A8Proc, A8Process, A8World, A8_LAUNCH, a8_ctx, a8_frozen, a8_phase, a8_ready, a8_stat
from test_s7_support import Fake, FakeClock, matrix


class A8Window(unittest.TestCase):
    """1.0.1 (#678): A8 in the accounting, the /proc reads, the guards, the decision and the run on a simulated app."""

    def test_a8_is_listed_after_a2_and_needs_the_launch(self):
        fresh = evidence.FLOWS['fresh']
        self.assertEqual(fresh[fresh.index('A2') + 1], 'A8')
        self.assertEqual(evidence.NEEDS['fresh']['A8'], {'A1', 'A2'})
        self.assertIn('A8', evidence.REQUIRES_NATIVE)
        self.assertRegex(evidence.CASE_ROWS['A8'], '^1\\.0\\.1 \ubb36\uc74c A8$')
        self.assertEqual(evidence.gates_for('fresh', 'A8'), ['installer', 'native_identity', 'fixture'])
        self.assertEqual(driver.selected_cases('fresh', 'A1,A2,A8'), ['A1', 'A2', 'A8'])
        with self.assertRaisesRegex(ValueError, 'A8 requires A1,A2'):
            driver.selected_cases('fresh', 'A8')
        m = matrix('fresh', Q0=True)
        m['gates'].update(installer={'status': 'PASS'}, native_identity={'status': 'PASS'}, fixture={'status': 'PASS'})
        with self.assertRaises(ValueError):
            evidence.record(m, 'A8', 'PASS', ['cases/A8.json'], surface='wsl-artifact')
        evidence.record(m, 'A8', 'PASS', ['cases/A8.json'], surface='installed-native')
        self.assertIn('a8_window', validate.NATIVE_MODULES)
        self.assertIn('window_agent', validate.NATIVE_NAMES)
        source = inspect.getsource(driver.Session.fresh_flow)
        self.assertLess(source.index("self.case_result('A2'"), source.index("self.run_case('A8'"))
        self.assertLess(source.index("self.run_case('A8'"), source.index("self.guarded(('W1-D'"))

    def test_window_agent_is_one_long_lived_process(self):
        seen = {}

        class Started:
            def __init__(self, script, limit=200):
                seen.update(script=script, limit=limit)
        stub = Fake(windows=lambda p: 'C:\\h\\' + Path(p).name, ownership=Path('/run/ownership-owned-x.json'))
        with patch.object(common, 'LineProcess', Started):
            driver.NativeOps(stub).window_agent(a8_window.AGENT_SECONDS)
        for part in ("native-window.ps1')", "-Ownership 'C:\\h\\ownership-owned-x.json'", f"-WaitSeconds '{a8_window.AGENT_SECONDS}'", "-HelperRoot 'C:\\h\\harness'"):
            self.assertIn(part, seen['script'])
        for part in ('ExecutionPolicy', '-Action', 'native-lifecycle.ps1'):
            self.assertNotIn(part, seen['script'])
        self.assertEqual(seen['limit'], 64)

    def test_proc_parsing(self):
        row = a8_window.parse_stat(a8_stat(5000, 'tokio (rt) w', 4242, 600, cminflt=33, cticks=4))
        self.assertEqual(row, {'pid': 5000, 'comm': 'tokio (rt) w', 'ppid': 4242, 'cminflt': 33, 'cticks': 4, 'start': 600})
        own = a8_window.parse_stat(Path('/proc/self/stat').read_text())
        self.assertEqual((own['pid'], own['ppid']), (os.getpid(), os.getppid()))
        self.assertEqual(own['start'], int(Path('/proc/self/stat').read_text().rsplit(')', 1)[1].split()[19]))  # update_flow's own read
        with self.assertRaises(ValueError):
            a8_window.parse_stat('garbage')
        self.assertEqual(a8_window.parse_io('rchar: 1200\nwchar: 34\nsyscr: 9\n'), 1234)
        with tempfile.TemporaryDirectory() as tmp:
            proc = A8Proc(tmp)
            devbox, docker = proc.binary('devbox-' + 'a' * 64), proc.binary('docker')
            proc.process(4242, 'devbox', 1, 500, devbox, tasks={4242: [5000], 4243: [5001]})
            proc.process(5000, 'docker', 4242, 600, docker, cmdline=('docker', 'ps', '--format', 'json', 'x' * 60, 'more'))
            proc.process(5001, 'tokio-runtime-w', 4242, 601, devbox)
            proc.process(5002, 'bash', 77, 602, devbox)
            self.assertEqual(a8_window.children_of(proc.root, 4242), {5000, 5001})
            self.assertEqual(a8_window.child_row(proc.root, 5000, 4242), ((5000, 600), 'docker', True))
            self.assertEqual(a8_window.child_row(proc.root, 5001, 4242), ((5001, 601), 'tokio-runtime-w', False))  # before its exec
            self.assertIsNone(a8_window.child_row(proc.root, 5002, 4242))  # another parent
            self.assertIsNone(a8_window.child_row(proc.root, 5999, 4242))  # gone
            self.assertEqual(a8_window.child_args(proc.root, 5000), ['ps', '--format', 'json', 'x' * 40])
            # Named otherwise, a child is still docker by its executable.
            proc.process(5003, 'dockerd-shim', 4242, 603, docker)
            self.assertTrue(a8_window.child_row(proc.root, 5003, 4242)[2])
            # Without children files: every process whose parent is the daemon.
            for children in (proc.root / '4242' / 'task').glob('*/children'):
                children.unlink()
            self.assertEqual(a8_window.children_of(proc.root, 4242), {5000, 5001, 5003})
            with self.assertRaises(OSError):
                a8_window.children_of(proc.root, 4999)
            empty = Path(tmp) / 'empty'
            empty.mkdir()
            proc.process(4242, 'devbox', 1, 500, devbox, environ=('HOME=/h', 'PATH=%s:%s' % (empty, proc.bin), 'TOKEN=secret'))
            self.assertEqual(a8_window.docker_on_path(proc.root, 4242), str(docker))
            proc.process(4242, 'devbox', 1, 500, devbox, environ=('PATH=%s' % empty,))
            self.assertIsNone(a8_window.docker_on_path(proc.root, 4242))

    def test_daemon_identity_is_the_proven_daemon_without_an_rpc(self):
        with tempfile.TemporaryDirectory() as tmp:
            proc = A8Proc(tmp)
            devbox, other = proc.binary('devbox-' + 'a' * 64), proc.binary('devbox-' + 'b' * 64)
            proc.process(4242, 'devbox', 1, 500, devbox, environ=('PATH=%s' % proc.bin,))
            proof = {'status': 'PASS', 'phase': 'candidate', 'runningPid': 4242, 'invocationId': 'inv-1', 'verifiedTarget': str(devbox)}
            unit = {'ActiveState': 'active', 'MainPID': '4242', 'InvocationID': 'inv-1'}
            daemon = a8_window.daemon_identity(proof, unit, proc.root)
            self.assertEqual({k: daemon[k] for k in ('pid', 'start', 'invocationId', 'dockerPath')}, {'pid': 4242, 'start': 500, 'invocationId': 'inv-1', 'dockerPath': None})
            self.assertEqual(tuple(daemon['exe']), a8_window.exe_id(proc.root, 4242))
            for change in ({'MainPID': '4243'}, {'InvocationID': 'inv-2'}, {'ActiveState': 'activating'}):
                with self.assertRaises(ValueError):
                    a8_window.daemon_identity(proof, dict(unit, **change), proc.root)
            for change in ({'status': 'FAIL'}, {'phase': 'baseline'}, {'runningPid': '4242'}, {'runningPid': 1}, {'verifiedTarget': 'devbox'},
                           {'invocationId': None}):
                with self.assertRaises(ValueError):
                    a8_window.daemon_identity(dict(proof, **change), unit, proc.root)
            proc.process(4242, 'devbox', 1, 500, other)  # the PID runs another binary
            with self.assertRaisesRegex(ValueError, 'does not run the binary A2 proved'):
                a8_window.daemon_identity(proof, unit, proc.root)

    def test_sampler_reads_the_daemon_children_and_the_accept_bridges(self):
        with tempfile.TemporaryDirectory() as tmp:
            proc = A8Proc(tmp)
            devbox, docker, other = proc.binary('devbox-' + 'a' * 64), proc.binary('docker'), proc.binary('devbox-prod')
            proc.process(4242, 'devbox', 1, 500, devbox, tasks={4242: [], 4243: []}, cminflt=10, cticks=1)
            daemon = {'pid': 4242, 'start': 500, 'exe': list(a8_window.exe_id(proc.root, 4242))}
            found = {(900, '400'), (901, '401')}
            proc.process(900, 'devbox', 1, 400, devbox, io=(1000, 500))  # ran before the sampler: counts from the first scan
            proc.process(901, 'devbox', 1, 401, other, io=(5, 5))  # another binary's bridge (prod): never read
            clock = FakeClock()
            sampler = a8_window.Sampler(daemon, proc=proc.root, clock=clock, scan_every=2, find=lambda root: set(found))

            def tick():  # as the two threads do: the child read every 20 ms, here once before each sample
                sampler.scan()
                sampler.sample()
            tick()
            proc.process(5000, 'tokio-runtime-w', 4242, 600, devbox)  # a child seen before its exec
            (proc.root / '4242' / 'task' / '4243' / 'children').write_text('5000 ')
            proc.process(900, 'devbox', 1, 400, devbox, io=(1300, 600))
            clock.now += 0.1
            tick()
            proc.process(5000, 'docker', 4242, 600, docker, cmdline=('docker', 'ps', '--format', 'json'))
            proc.process(902, 'devbox', 1, 20000, devbox, io=(70, 30))  # found after the first sample (a reconnect): counts from then
            found.add((902, '20000'))
            proc.process(4242, 'devbox', 1, 500, devbox, cminflt=40, cticks=3)
            clock.now += 0.1
            tick()
            (proc.root / '4242' / 'task' / '4243' / 'children').write_text('')
            shutil.rmtree(proc.root / '900')
            clock.now += 0.1
            tick()
            self.assertEqual([row[1:] for row in sampler.rows], [[0, 0, 10, 1], [0, 400, 10, 1], [1, 0, 40, 3], [0, 0, 40, 3]])
            child = sampler.children[(5000, 600)]
            self.assertEqual((child['docker'], round(child['first'], 3), round(child['last'], 3), child['args']), (True, 1000.1, 1000.2, ['ps', '--format', 'json']))
            self.assertEqual(sorted(sampler.bridges), [(900, 400), (902, 20000)])
            old = sampler.bridges[(900, 400)]
            self.assertEqual((old['total'] - old['base'], round(old['gone'], 3)), (400, 1000.3))
            late = sampler.bridges[(902, 20000)]
            self.assertEqual((late['base'], late['late'], old['late']), (100, True, False))  # its 100 earlier bytes are not the case's
            proc.process(902, 'devbox', 1, 20000, devbox, io=(100, 50))
            # A `docker` child that lives between two samples is caught by a child read (`docker ps` lives 30-40 ms).
            clock.now += 0.02
            proc.process(5001, 'docker', 4242, 700, docker, cmdline=('docker', 'ps'))
            (proc.root / '4242' / 'task' / '4243' / 'children').write_text('5001 ')
            sampler.scan()
            (proc.root / '4242' / 'task' / '4243' / 'children').write_text('')
            shutil.rmtree(proc.root / '5001')
            clock.now += 0.02
            sampler.scan()
            clock.now += 0.06
            sampler.sample()
            self.assertEqual((round(sampler.children[(5001, 700)]['first'], 3), sampler.rows[-1][1], sampler.rows[-1][2]), (1000.32, 0, 50))
            self.assertEqual((len(sampler.scans), sampler.count, sampler.scan_errors, sampler.errors), (6, 5, 0, 0))
            self.assertIsNone(sampler.changed)
            # A daemon that restarted under the same PID is seen: its samples are not kept and its children not read.
            proc.process(4242, 'devbox', 1, 999, devbox, tasks={4242: [5002]})
            proc.process(5002, 'docker', 4242, 800, docker)
            clock.now += 0.1
            tick()
            sampler.scan()
            self.assertEqual((round(sampler.changed, 3), len(sampler.rows), sampler.count), (1000.5, 5, 6))
            self.assertNotIn((5002, 800), sampler.children)
            self.assertEqual(len(sampler.scans), 6)  # no read of another process's children counts as one
            # A daemon that is gone: the read fails and is counted, never raised, and is no read (it shows as a gap).
            gone = a8_window.Sampler(dict(daemon, pid=4999), proc=proc.root, clock=clock, find=lambda root: set())
            gone.scan()
            self.assertEqual((gone.scan_errors, gone.first_scan_error.split(':')[0], gone.scans), (1, 'FileNotFoundError', []))

    def test_sampler_threads_read_and_stop(self):
        with tempfile.TemporaryDirectory() as tmp:
            proc = A8Proc(tmp)
            devbox = proc.binary('devbox-' + 'a' * 64)
            proc.process(4242, 'devbox', 1, 500, devbox, tasks={4242: []})
            daemon = {'pid': 4242, 'start': 500, 'exe': list(a8_window.exe_id(proc.root, 4242))}
            sampler = a8_window.Sampler(daemon, proc=proc.root, find=lambda root: set()).start()
            deadline = time.monotonic() + 5
            while (len(sampler.scans) < 10 or len(sampler.rows) < 3) and time.monotonic() < deadline:
                time.sleep(0.02)
            sampler.finish()
            self.assertTrue(all(not thread.is_alive() for thread in sampler.threads))
            self.assertGreaterEqual(len(sampler.scans), 10)
            self.assertGreater(len(sampler.scans), 2 * len(sampler.rows))  # the child reads run more often than the samples
            settled = (len(sampler.scans), len(sampler.rows))
            time.sleep(0.15)
            self.assertEqual((len(sampler.scans), len(sampler.rows)), settled)

    def test_sampler_finishes_before_consuming_results(self):
        sampler = a8_window.Sampler({})
        class StuckThread:
            def join(self, timeout):
                pass
            def is_alive(self):
                return True
        sampler.threads = [StuckThread()]
        with self.assertRaisesRegex(RuntimeError, 'did not stop'):
            sampler.finish()

    def test_first_identity_change_is_retained_across_workers(self):
        sampler = a8_window.Sampler({})
        sampler.mark_changed(12.5)
        sampler.mark_changed(12.4)
        sampler.mark_changed(12.7)
        self.assertEqual(sampler.changed, 12.4)

    def test_max_step_covers_the_window_edges(self):
        times = [0.0, 0.1, 0.2, 0.9, 1.0, 1.1]
        self.assertEqual(a8_decision.max_step(times, 0.05, 1.05), 0.7)
        self.assertEqual(a8_decision.max_step([0.0, 0.1], 5.0, 6.0), 1.0)  # no sample inside
        self.assertEqual(a8_decision.max_step([0.0, 1.5, 9.0], 1.0, 2.0), 0.5)
        self.assertEqual(a8_decision.max_step([1.5], 1.0, 2.0), 0.5)  # the window's own edges count

    def test_ready_must_be_a2s_app_and_its_shown_main_window(self):
        self.assertIsNone(a8_decision.ready_problem(a8_ready(), A8_LAUNCH))
        self.assertIsNone(a8_decision.ready_problem(a8_ready(title='Devbox'), A8_LAUNCH))
        for change, words in (({'ok': False, 'reason': 'found 0'}, 'no owned main window: found 0'), ({'pid': 32}, 'not A2'),
                              ({'startedUtc': 'other'}, 'not A2'), ({'executable': 'C:\\Devbox\\Devbox.exe'}, 'another executable'),
                              ({'title': 'Other'}, 'no main window'), ({'class': 'Chrome_WidgetWin_1'}, 'no main window'), ({'hwnd': 0}, 'no main window'),
                              ({'state': {'pid': 31, 'visible': False, 'iconic': False}}, 'visible and restored'),
                              ({'state': {'pid': 31, 'visible': True, 'iconic': True}}, 'visible and restored'),
                              ({'trayWindows': 0}, 'WM_CLOSE would quit it'), ({'event': 'expired'}, 'did not answer ready')):
            self.assertIn(words, a8_decision.ready_problem(a8_ready(**change), A8_LAUNCH), change)
        self.assertIn('did not answer', a8_decision.ready_problem(None, A8_LAUNCH))
        self.assertIn('another executable', a8_decision.ready_problem(a8_ready(), dict(A8_LAUNCH, executable=None)))

    def test_each_command_needs_its_effect_on_the_same_window(self):
        ready = a8_ready()
        shown = {'pid': 31, 'visible': True, 'iconic': False}
        cases = (('close', {'event': 'close', 'posted': True, 'after': dict(shown, visible=False)}, None),
                 ('close', {'event': 'close', 'posted': True, 'after': shown}, 'state'),
                 ('close', {'event': 'close', 'gone': True, 'why': 'the handle is no longer a window'}, 'gone'),
                 ('close', {'event': 'close', 'refused': 'The owned app has no tray window, so a close would quit it'}, 'refused'),
                 ('close', {'event': 'close', 'posted': False, 'postError': 5}, 'post'),
                 ('close', {'event': 'close', 'error': 'boom'}, 'agent'),
                 ('close', {'event': 'expired'}, 'agent'),
                 ('close', None, 'agent'),
                 ('minimize', {'event': 'minimize', 'posted': True, 'after': dict(shown, iconic=True)}, None),
                 ('minimize', {'event': 'minimize', 'posted': True, 'after': dict(shown, iconic=True, pid=0)}, 'gone'),
                 ('minimize', {'event': 'minimize', 'posted': True, 'after': dict(shown, pid=77, iconic=True)}, 'gone'),
                 ('restore', {'event': 'restore', 'posted': True, 'after': shown}, None),
                 ('restore', {'event': 'restore', 'posted': True, 'after': dict(shown, iconic=True)}, 'state'),
                 ('launch', {'event': 'launch', 'started': True, 'second': {'pid': 99, 'exited': True, 'exitCode': 0}, 'after': shown}, None),
                 ('launch', {'event': 'launch', 'started': True, 'second': {'pid': 99, 'exited': False, 'exitCode': -1}, 'after': shown}, 'secondInstance'),
                 ('launch', {'event': 'launch', 'started': True, 'second': {'pid': 99, 'exited': True, 'exitCode': 3}, 'after': shown}, 'secondInstance'),
                 ('launch', {'event': 'launch', 'started': True, 'second': {'pid': 99, 'exited': True, 'exitCode': 0}, 'after': dict(shown, visible=False)}, 'state'),
                 ('launch', {'event': 'launch', 'refused': 'The owned executable failed its check: changed'}, 'refused'),
                 ('launch', {'event': 'launch', 'started': False}, 'agent'))
        for command, reply, kind in cases:
            problem = a8_decision.step_problem(command, reply, ready)
            self.assertEqual(problem and problem['kind'], kind, (command, reply))
        self.assertIn('did not hide after WM_CLOSE', a8_decision.step_problem(*cases[1][:2], ready)['why'])
        self.assertIn('teardown stops it', a8_decision.step_problem('launch', cases[14][1], ready)['why'])

    def test_the_agent_sends_only_its_commands_and_takes_only_their_answers(self):
        clock = FakeClock()
        world = A8World(clock)
        process = A8Process(world, a8_ready())
        agent = a8_window.Agent(process, clock)
        self.assertEqual(agent.reply(5, 'ready')['event'], 'ready')
        for word in ('kill', 'close; Stop-Process', '', 'Close', 'idle 1'):
            with self.assertRaises(ValueError):
                agent.ask(word, 5)
        self.assertEqual(process.sent, [])
        sent, answer, answered = agent.ask('close', 5)
        self.assertEqual((answer['event'], answer['n'], round(answered - sent, 2)), ('close', 1, 0.15))
        self.assertEqual(agent.noise, ['Windows PowerShell noise'])
        world.drop.add('minimize')
        self.assertIsNone(agent.ask('minimize', 5)[1])  # no answer: None, never an exception
        # The answer to minimize comes after its wait ran out, and an old answer repeats: the next command takes neither.
        process.lines.append(json.dumps({'event': 'minimize', 'n': 2, 'ms': 1.0, 'posted': True}))
        process.lines.append(json.dumps({'event': 'state', 'n': 1, 'ms': 1.5}))
        answer = agent.ask('state', 5)[1]
        self.assertEqual((answer['event'], answer['n']), ('state', 3))
        self.assertEqual([(late['event'], late['n'], late['waitingFor']) for late in agent.late], [('minimize', 2, ['state', 3]), ('state', 1, ['state', 3])])
        # The agent's own end of its time answers any command.
        process.lines.append(json.dumps({'event': 'expired', 'n': 3, 'ms': 2.0}))
        world.drop.add('restore')
        self.assertEqual(agent.ask('restore', 5)[1]['event'], 'expired')

    def test_decision_passes_on_every_signal_path(self):
        self.assertEqual(a8_decision.decide(a8_ctx())[:2], ('PASS', None))
        status, reason, details = a8_decision.decide(a8_ctx())
        self.assertEqual((details['mode'], details['failKinds'], details['bridgeShares']['H1']), ('docker', [], 0.04))
        # The bridge did not work: the hidden phases are decided from the children only, and the reason says so.
        quiet = a8_ctx(V0=a8_phase('V0', 4, rate=0.0, bridges=0))
        self.assertEqual(a8_decision.decide(quiet)[0], 'PASS')
        self.assertIn('decided from the `docker` children only', a8_decision.decide(quiet)[1])
        # No docker child at any time: the bridge bytes decide, and the reason says so.
        bridge = a8_ctx(**{name: a8_phase(name, 0, first=None, rate=40.0 if name in ('H1', 'M1') else 1000.0) for name in ('V0', 'H1', 'S1', 'M1', 'R1')})
        bridge.update(dockerSeen=False, dockerPath=None)
        status, reason, details = a8_decision.decide(bridge)
        self.assertEqual((status, details['mode']), ('PASS', 'bridge'))
        self.assertIn('Decided from the bridge bytes only', reason)
        self.assertIn('on the daemon PATH: none', reason)

    def test_decision_names_the_two_failures_apart(self):
        # A visible phase without polls is the frozen-data failure, named by phase.
        for name, phase in (('V0', a8_frozen('V0', 1)), ('S1', a8_frozen('S1', 3, first=4.2)), ('R1', a8_frozen('R1', 1, first=0.3)),
                            ('S1', a8_frozen('S1', 0))):
            status, reason, details = a8_decision.decide(a8_ctx(**{name: phase}))
            self.assertEqual((status, details['failKinds'], details['notRunKind']), ('FAIL', [a8_decision.FROZEN], None), name)
            self.assertIn('Visible window did not poll in %s (frozen data)' % name, reason)
            self.assertNotIn('#678', reason)
        self.assertIn('first `docker` child 4.2 s after the second start (needs <= 3 s)', a8_decision.decide(a8_ctx(S1=a8_frozen('S1', 3, first=4.2)))[1])
        self.assertIn('no `docker` child after the second start', a8_decision.decide(a8_ctx(S1=a8_frozen('S1', 0)))[1])
        self.assertIn('reaped children worth 7 minor faults', a8_decision.decide(a8_ctx(V0=a8_frozen('V0', 1)))[1])
        # A hidden phase with polls is #678 not fixed: by a child after the settle, or by the bridge bytes alone.
        for name, phase, words in (('H1', a8_phase('H1', 1, rate=40.0), '1 `docker` children after the 2 s settle (needs 0)'),
                                   ('M1', a8_phase('M1', 0, rate=600.0), 'bridge 600 B/s, 60% of V0 (needs <= 25%)')):
            status, reason, details = a8_decision.decide(a8_ctx(**{name: phase}))
            self.assertEqual((status, details['failKinds']), ('FAIL', [a8_decision.LEAK]), name)
            self.assertIn('Hidden window still polled in %s (#678 not fixed): %s' % (name, words), reason)
        both = a8_decision.decide(a8_ctx(H1=a8_phase('H1', 2, rate=40.0), R1=a8_frozen('R1', 0)))
        self.assertEqual((both[0], both[2]['failKinds']), ('FAIL', [a8_decision.LEAK, a8_decision.FROZEN]))
        # A V0 that never polled, with docker working elsewhere, is not "docker missing"; and its quiet bridge is no reference
        # for the hidden phases, which are judged by their children only.
        frozen = a8_decision.decide(a8_ctx(V0=a8_frozen('V0', 0)))
        self.assertEqual((frozen[0], frozen[2]['mode'], frozen[2]['failKinds'], frozen[2]['bridgeShares'].get('H1')),
                         ('FAIL', 'docker', [a8_decision.FROZEN], None))
        self.assertIn("V0's bridge bytes are then no reference for the hidden phases", frozen[1])
        # Bridge-only: a shown phase that stays as quiet as a hidden one did not poll.
        bridge = a8_ctx(**{name: a8_phase(name, 0, first=None, rate=40.0 if name in ('H1', 'M1', 'R1') else 1000.0) for name in ('V0', 'H1', 'S1', 'M1', 'R1')})
        bridge.update(dockerSeen=False)
        status, reason, details = a8_decision.decide(bridge)
        self.assertEqual((status, details['failKinds']), ('FAIL', [a8_decision.FROZEN]))
        self.assertIn('Visible window did not poll in R1', reason)
        late = dict(bridge, phases=dict(bridge['phases'], R1=a8_phase('R1', 0, first=None, per=[0, 0, 0, 0, 0, 0, 4000, 4000])))
        self.assertIn('no second above 25% of V0 within 3 s of SC_RESTORE', a8_decision.decide(late)[1])

    def test_decision_tells_a_sampling_miss_from_frozen_data(self):
        # Too few children, but the bridge carried the polls: the child reads missed them (NOT_RUN sampling-miss), not FAIL.
        for name, phase in (('S1', a8_phase('S1', 1, first=3.4)), ('R1', a8_phase('R1', 0, first=None)), ('V0', a8_phase('V0', 1))):
            status, reason, details = a8_decision.decide(a8_ctx(**{name: phase}))
            self.assertEqual((status, details['notRunKind'], details['failKinds']), ('NOT_RUN', 'sampling-miss', []), name)
            self.assertTrue(reason.startswith('sampling-miss in %s: ' % name), reason)
        self.assertIn('but its bridge carried the polls (1000 B/s, 100% of V0, from second 0 after the second start)',
                      a8_decision.decide(a8_ctx(S1=a8_phase('S1', 1, first=3.4)))[1])
        self.assertIn('but every hidden phase moved at most 25% of its bridge bytes', a8_decision.decide(a8_ctx(V0=a8_phase('V0', 1)))[1])
        # A V0 without a single child is not excused by its bytes (A2's start-up loads): FAIL, frozen.
        status, _, details = a8_decision.decide(a8_ctx(V0=a8_phase('V0', 0)))
        self.assertEqual((status, details['failKinds']), ('FAIL', [a8_decision.FROZEN]))
        # A bridge that comes up late, or stays as quiet as a hidden phase, does not excuse the shortfall.
        for phase in (a8_phase('R1', 1, first=None, per=[40, 40, 40, 4000, 4000, 4000, 4000, 4000]), a8_frozen('R1', 1)):
            self.assertEqual(a8_decision.decide(a8_ctx(R1=phase))[2]['failKinds'], [a8_decision.FROZEN])
        # The first child late, with the reads leaving more than 30 ms in the 3 s after the action: NOT_RUN sampling-gap.
        status, reason, details = a8_decision.decide(a8_ctx(R1=a8_frozen('R1', 2, first=3.2, early=0.045)))
        self.assertEqual((status, details['notRunKind']), ('NOT_RUN', 'sampling-gap'))
        self.assertIn('the child reads left 0.045 s without a read within 3 s of SC_RESTORE (more than 0.03 s)', reason)
        self.assertEqual(a8_decision.decide(a8_ctx(R1=a8_frozen('R1', 1, early=0.045)))[2]['notRunKind'], 'sampling-gap')  # one child short
        # No gap over 30 ms, or two children short: FAIL.
        self.assertEqual(a8_decision.decide(a8_ctx(R1=a8_frozen('R1', 2, first=3.2, early=0.03)))[0], 'FAIL')
        self.assertEqual(a8_decision.decide(a8_ctx(R1=a8_frozen('R1', 0, early=0.2)))[0], 'FAIL')
        # A FAIL elsewhere stays a FAIL, and says what was not judged.
        status, reason, details = a8_decision.decide(a8_ctx(H1=a8_phase('H1', 1, rate=40.0), S1=a8_phase('S1', 1, first=3.4)))
        self.assertEqual((status, details['failKinds']), ('FAIL', [a8_decision.LEAK]))
        self.assertIn('; sampling-miss in S1: ', reason)

    def test_decision_not_run_and_fail_without_a_judgment(self):
        self.assertEqual(a8_decision.decide(dict(a8_ctx(), a2='FAIL'))[:2], ('NOT_RUN', 'A8 needs A2 (the owned launch that painted first data); A2 is FAIL'))
        self.assertEqual(a8_decision.decide(dict(a8_ctx(), ready='the main window is not visible'))[:2], ('NOT_RUN', 'Precondition: the main window is not visible'))
        neither = a8_ctx(V0=a8_phase('V0', 0, rate=0.0, bridges=0))
        neither.update(dockerSeen=False, dockerPath=None)
        status, reason, _ = a8_decision.decide(neither)
        self.assertEqual(status, 'NOT_RUN')
        self.assertIn('Neither signal worked', reason)
        changed = dict(a8_ctx(), daemonChanged=31.5)
        self.assertEqual(a8_decision.decide(changed)[0], 'NOT_RUN')
        self.assertIn('The accept daemon changed during A8 (31.5 s', a8_decision.decide(changed)[1])
        gap = a8_ctx(H1=a8_phase('H1', 0, rate=40.0, step=0.8))
        self.assertEqual(a8_decision.decide(gap)[0], 'NOT_RUN')
        self.assertIn('0.8 s without a sample in H1', a8_decision.decide(gap)[1])
        # A gap in the child reads could hide a whole `docker` child: no judgment, though the phase looks fine or frozen.
        for phase in (a8_phase('M1', 0, rate=40.0, reads=0.3), a8_phase('R1', 0, first=None, reads=0.3)):
            status, reason, _ = a8_decision.decide(a8_ctx(**{phase['phase']: phase}))
            self.assertEqual(status, 'NOT_RUN')
            self.assertIn('The WSL child reads left 0.3 s without a read in %s (more than 0.2 s)' % phase['phase'], reason)
        self.assertEqual(a8_decision.decide(a8_ctx(M1=a8_phase('M1', 0, rate=40.0, reads=0.2)))[0], 'PASS')

        def stopped(phase, kind, why, left=None, **phases):
            ctx = dict(a8_ctx(**phases), left=left)
            names = [p[0] for p in a8_decision.PLAN]
            for later in names[names.index(phase):]:
                ctx['phases'].pop(later, None)
            for step in ctx['steps']:
                if step['phase'] == phase:
                    step['problem'] = {'kind': kind, 'why': why}
            return a8_decision.decide(ctx)
        status, reason, details = stopped('H1', 'gone', 'the handle is no longer a window')
        self.assertEqual((status, details['failKinds']), ('FAIL', ['window-gone']))
        self.assertIn('The owned main window went at H1 (the handle is no longer a window): the product quit or closed it', reason)
        status, reason, details = stopped('S1', 'secondInstance', 'the second start still ran after 5 s')
        self.assertEqual((status, details['failKinds']), ('FAIL', ['second-instance']))
        status, reason, details = stopped('H1', 'state', 'the window did not hide after WM_CLOSE (visible=True, iconic=False)')
        self.assertEqual(status, 'NOT_RUN')
        self.assertTrue(reason.startswith('H1: the window did not hide after WM_CLOSE'))
        self.assertEqual(stopped('M1', 'refused', 'guard')[0], 'NOT_RUN')
        status, _, details = stopped('R1', 'deadline', 'the case would pass its 90 s bound in R1')
        self.assertEqual((status, details['notRunKind']), ('NOT_RUN', 'deadline'))
        # The user stayed active: NOT_RUN user-active, named by the phase it kept from running, and how the window was left.
        status, reason, details = stopped('S1', 'userActive', 'keyboard or mouse input in the session within 30 s at each of 24 checks', left='hidden')
        self.assertEqual((status, details['notRunKind'], details['failKinds']), ('NOT_RUN', 'user-active', []))
        self.assertTrue(reason.startswith('user-active before S1 (the second start): keyboard or mouse input'), reason)
        self.assertTrue(reason.endswith('so the phases from there on were not judged; the window was left hidden'), reason)
        self.assertTrue(stopped('R1', 'userActive', 'x', left='minimized')[1].endswith('; the window was left minimized'))
        self.assertNotIn('left', stopped('H1', 'userActive', 'x', left='shown')[1])
        for ctx, kind in ((dict(a8_ctx(), a2='FAIL'), 'needs-a2'), (dict(a8_ctx(), ready='x'), 'precondition'), (changed, 'daemon-changed'),
                          (gap, 'sampler-gap'), (neither, 'no-signal')):
            self.assertEqual(a8_decision.decide(ctx)[2]['notRunKind'], kind)
        self.assertIsNone(a8_decision.decide(a8_ctx())[2]['notRunKind'])
        # A phase that was observed and failed stays a FAIL when a later command stopped the case.
        status, reason, details = stopped('S1', 'agent', 'no answer', H1=a8_phase('H1', 2, rate=40.0))
        self.assertEqual((status, details['failKinds']), ('FAIL', [a8_decision.LEAK]))
        self.assertIn('the case stopped at S1: no answer', reason)
