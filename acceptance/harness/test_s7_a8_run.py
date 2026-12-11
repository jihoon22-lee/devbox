from pathlib import Path
import a8_decision
import a8_window
import common
import inspect
import json
import re
import tempfile
import unittest
import validate
from test_s7_a8_fakes import A8Proc, A8Process, A8Samples, A8World, A8_LAUNCH, a8_ready
from test_s7_support import BASE, Fake, FakeClock


class A8Run(unittest.TestCase):
    def a8_run(self, product='fixed', a2='PASS', drop=(), gone=None, ready=None, late=0.0, inputs=(), alt=False, race=0):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name)
        (root / 'cases').mkdir()
        proc = A8Proc(root)
        devbox = proc.binary('devbox-' + 'a' * 64)
        proc.process(4242, 'devbox', 1, 500, devbox, environ=('PATH=/usr/bin',))
        (root / 'native-launch-candidate.json').write_text(json.dumps(dict(A8_LAUNCH, stdout='x', cdpPort=0)))
        (root / 'instance-proof-candidate.json').write_text(json.dumps({'status': 'PASS', 'phase': 'candidate', 'runningPid': 4242, 'invocationId': 'inv',
                                                                        'verifiedTarget': str(devbox)}))
        results = []
        session = Fake(matrix={'cases': {'A2': {'status': a2}}}, evidence=root,
                       case_result=lambda case, status, files, reason=None, **details: results.append(dict(details, case=case, status=status, files=files, reason=reason)))
        clock = FakeClock()
        world = A8World(clock, product=product, drop=drop, gone=gone, inputs=inputs, alt=alt, race=race)
        process = A8Process(world, ready or a8_ready())
        agents = []

        def window_agent(seconds):
            agents.append(seconds)
            clock.now += late  # the agent's PowerShell start
            return process
        began = clock.now
        status = a8_window.run(session, Fake(window_agent=window_agent), lambda name: {'ActiveState': 'active', 'MainPID': '4242', 'InvocationID': 'inv'},
                               clock=clock, proc=proc.root, sampler=lambda daemon, proc, clock: A8Samples(world, daemon, proc, clock))
        evidence_row = json.loads((root / 'cases' / 'A8.json').read_text()) if (root / 'cases' / 'A8.json').exists() else None
        return status, results, process, evidence_row, agents, clock.now - began

    @staticmethod
    def actions(process):
        """What the driver sent, without the gate's idle checks."""
        return [command for command in process.sent if command != 'idle']

    def test_run_passes_on_the_fixed_app_and_leaves_the_window_shown(self):
        status, results, process, row, agents, _ = self.a8_run()
        self.assertEqual((status, results[0]['status'], results[0]['reason'], results[0]['surface']), ('PASS', 'PASS', None, 'installed-native'))
        self.assertEqual(results[0]['files'], ['cases/A8.json'])
        # Each window change comes right after one idle check (the user was away).
        self.assertEqual(process.sent, ['idle', 'close', 'idle', 'launch', 'idle', 'minimize', 'idle', 'restore', 'state', 'end'])
        self.assertEqual((agents, process.closed), ([a8_window.AGENT_SECONDS], a8_window.CLOSE_SECONDS))
        self.assertEqual(results[0]['finalWindow'], {'pid': 31, 'visible': True, 'iconic': False, 'class': 'Tauri Window'})
        self.assertEqual((results[0]['windowLeft'], results[0]['notRunKind'], results[0]['idleWaitedSeconds']), ('shown', None, 0.6))
        self.assertEqual([(g['phase'], g['passed'], len(g['checks'])) for g in row['gates']], [('H1', True, 1), ('S1', True, 1), ('M1', True, 1), ('R1', True, 1)])
        steps = {s['phase']: s for s in row['steps']}
        self.assertEqual(steps['V0']['observe'][1] - steps['V0']['observe'][0], 12.0)
        self.assertAlmostEqual(steps['H1']['observe'][0], steps['H1']['answered'] + a8_decision.SETTLE, places=3)
        # A shown phase starts at its action on the agent's stopwatch: the post, or the end of the second start.
        for name in ('S1', 'R1'):
            self.assertAlmostEqual(steps[name]['observe'][0], steps[name]['acted'], places=3)
            self.assertAlmostEqual(steps[name]['acted'], steps[name]['answered'] - 0.1, places=3)
            self.assertLess(steps[name]['sent'], steps[name]['acted'])
        self.assertAlmostEqual(steps['M1']['observe'][0], steps['M1']['answered'] + a8_decision.SETTLE, places=3)
        self.assertLessEqual(steps['R1']['observe'][1], a8_window.CASE_SECONDS)
        phases = row['phases']
        self.assertGreaterEqual(phases['V0']['children'], 2)
        self.assertEqual((phases['H1']['children'], phases['M1']['children']), (0, 0))
        self.assertTrue(0.25 <= phases['S1']['firstChildSeconds'] <= 0.45, phases['S1']['firstChildSeconds'])  # the poll on show
        self.assertLessEqual(phases['S1']['firstReadGapSeconds'], 0.03)
        self.assertEqual(phases['S1']['childArgs'], ['ps --format json'])
        self.assertLessEqual(row['bridgeShares']['H1'], 0.25)
        self.assertEqual(row['samples']['columns'], ['t', 'dockerAlive', 'bridgeBytes', 'daemonCminflt', 'daemonCticks'])
        self.assertEqual((row['childIntervalSeconds'], row['childReads']['errors']), (0.02, 0))
        self.assertGreater(row['childReads']['count'], 4 * row['samples']['count'])
        self.assertLessEqual(phases['V0']['maxChildGapSeconds'], 0.03)
        self.assertGreaterEqual(phases['V0']['childReads'], 590)
        self.assertEqual((row['final']['repairs'], row['final']['left']), ([], 'shown'))
        self.assertEqual((row['agentNoise'], row['agentLate']), (['Windows PowerShell noise'], []))
        self.assertEqual(row['daemon']['pid'], 4242)

    def test_run_tells_a_leak_from_a_frozen_window(self):
        status, results, _, _, _, _ = self.a8_run('leaky')
        self.assertEqual((status, results[0]['failKinds']), ('FAIL', [a8_decision.LEAK]))
        self.assertIn('Hidden window still polled in H1 (#678 not fixed)', results[0]['reason'])
        self.assertIn('Hidden window still polled in M1', results[0]['reason'])
        status, results, _, _, _, _ = self.a8_run('frozen')
        self.assertEqual((status, results[0]['failKinds']), ('FAIL', [a8_decision.FROZEN]))
        self.assertIn('Visible window did not poll in S1 (frozen data)', results[0]['reason'])
        self.assertIn('Visible window did not poll in R1', results[0]['reason'])

    def test_run_waits_for_the_user_to_be_idle_before_each_window_change(self):
        # Input until 40 s after the start: H1 waits until 30 s passed without input, then every phase runs, later by that wait.
        status, results, process, row, _, elapsed = self.a8_run(inputs=[1000.0 + k for k in range(0, 41, 2)])
        self.assertEqual((status, self.actions(process)), ('PASS', ['close', 'launch', 'minimize', 'restore', 'state', 'end']))
        h1 = row['gates'][0]
        self.assertEqual((h1['phase'], h1['passed']), ('H1', True))
        self.assertGreaterEqual(h1['checks'][-1][1], 30000)
        self.assertTrue(all(ms < 30000 for _, ms in h1['checks'][:-1]))
        self.assertAlmostEqual(h1['lastInputs'][0], 12.0, places=2)  # the check's time less its idle time: the input at 12 s
        self.assertAlmostEqual(h1['lastInputs'][-1], 40.0, places=2)
        self.assertGreater(h1['waited'], 55)
        self.assertLessEqual(max(b - a for (a, _), (b, _) in zip(h1['checks'], h1['checks'][1:])), a8_decision.IDLE_CHECK_SECONDS + 0.2)
        self.assertGreater(row['idleWaitedSeconds'], 55)
        self.assertLessEqual(elapsed, a8_window.CASE_SECONDS + a8_decision.IDLE_WAIT_SECONDS)
        # The app's own Alt when the second start takes the foreground resets the idle time: M1 waits for it too.
        status, results, process, row, _, _ = self.a8_run(alt=True)
        self.assertEqual(status, 'PASS')
        m1 = next(g for g in row['gates'] if g['phase'] == 'M1')
        self.assertGreater(m1['waited'], 20)
        s1 = next(s for s in row['steps'] if s['phase'] == 'S1')
        self.assertLess(s1['reply']['idleAfterMs'], 1000)  # the start's own input shows in its answer
        # Input between the gate's check and the agent's own: the agent does not act, and the gate waits again.
        status, results, process, row, _, _ = self.a8_run(race=1)
        self.assertEqual((status, process.sent.count('close')), ('PASS', 2))
        self.assertTrue(row['steps'][1]['reply']['posted'])
        # Three times in a row: the case stops there, NOT_RUN user-active, with nothing posted.
        status, results, process, row, _, _ = self.a8_run(race=3)
        self.assertEqual((status, results[0]['notRunKind'], process.sent.count('close')), ('NOT_RUN', 'user-active', 3))
        self.assertRegex(results[0]['reason'], r'^user-active before H1 \(WM_CLOSE\): input in the session 1[12]\d ms before WM_CLOSE, ')
        self.assertEqual(results[0]['windowLeft'], 'shown')

    def test_run_stops_when_the_user_stays_active(self):
        # Active through the whole wait before H1: NOT_RUN user-active; nothing changed, the window is as A2 left it.
        status, results, process, row, _, elapsed = self.a8_run(inputs=[1000.0 + k for k in range(0, 400, 3)])
        self.assertEqual((status, results[0]['notRunKind'], results[0]['windowLeft']), ('NOT_RUN', 'user-active', 'shown'))
        self.assertTrue(results[0]['reason'].startswith('user-active before H1 (WM_CLOSE): keyboard or mouse input in the session'), results[0]['reason'])
        self.assertEqual(self.actions(process), ['state', 'end'])
        self.assertLessEqual(row['idleWaitedSeconds'], a8_decision.IDLE_WAIT_SECONDS)
        self.assertGreater(row['idleWaitedSeconds'], a8_decision.IDLE_WAIT_SECONDS - a8_decision.TIMEOUTS['idle'] - 0.5)
        self.assertLessEqual(elapsed, a8_window.CASE_SECONDS + a8_decision.IDLE_WAIT_SECONDS)
        # Active from H1 on: the window stays hidden, as H1 left it, since the repair's second start needs the gate as well.
        status, results, process, row, _, elapsed = self.a8_run(inputs=[1015.0 + k for k in range(0, 400, 3)])
        self.assertEqual((status, results[0]['notRunKind'], results[0]['windowLeft']), ('NOT_RUN', 'user-active', 'hidden'))
        self.assertTrue(results[0]['reason'].startswith('user-active before S1 (the second start): '))
        self.assertTrue(results[0]['reason'].endswith('; the window was left hidden'))
        self.assertEqual(self.actions(process), ['close', 'state', 'end'])
        self.assertTrue(row['final']['skipped'].startswith('launch: no time was left of the 120 s'))
        self.assertEqual(results[0]['finalWindow'], {'pid': 31, 'visible': False, 'iconic': False, 'class': 'Tauri Window'})
        self.assertLessEqual(elapsed, a8_window.CASE_SECONDS + a8_decision.IDLE_WAIT_SECONDS)
        # Active from M1 on: left minimized.
        status, results, process, row, _, _ = self.a8_run(inputs=[1045.0 + k for k in range(0, 400, 3)])
        self.assertEqual((results[0]['notRunKind'], results[0]['windowLeft'], self.actions(process)), ('user-active', 'minimized', ['close', 'launch', 'minimize', 'state', 'end']))
        # No input time from the agent: NOT_RUN, and no window changes.
        status, results, process, row, _, _ = self.a8_run(drop=('idle',))
        self.assertEqual((status, self.actions(process)), ('NOT_RUN', ['state', 'end']))
        self.assertIn('the window agent gave no time of the last user input before WM_CLOSE', results[0]['reason'])

    def test_run_stops_and_repairs_by_the_products_own_paths(self):
        # The window went at H1: FAIL; nothing more is sent to it but the state and the end.
        status, results, process, row, _, _ = self.a8_run(gone='close')
        self.assertEqual((status, results[0]['failKinds'], results[0]['windowLeft']), ('FAIL', ['window-gone'], 'gone'))
        self.assertEqual(process.sent, ['idle', 'close', 'state', 'end'])
        self.assertIn('skipped', row['final'])
        # No answer to the second start: NOT_RUN, and the hidden window is shown again by the second start, after the gate.
        status, results, process, row, _, _ = self.a8_run(drop=('launch',))
        self.assertEqual(status, 'NOT_RUN')
        self.assertIn('S1: the window agent did not answer launch within 10 s', results[0]['reason'])
        self.assertEqual(process.sent, ['idle', 'close', 'idle', 'launch', 'state', 'idle', 'launch', 'end'])
        # The window did not restore: NOT_RUN; the repair restores it.
        status, results, process, row, _, _ = self.a8_run(drop=('restore',))
        self.assertEqual(status, 'NOT_RUN')
        self.assertEqual(process.sent, ['idle', 'close', 'idle', 'launch', 'idle', 'minimize', 'idle', 'restore', 'state', 'idle', 'restore', 'end'])
        # A2 did not pass: nothing starts.
        status, results, process, row, agents, _ = self.a8_run(a2='FAIL')
        self.assertEqual((status, agents, process.sent), ('NOT_RUN', [], []))
        # A window that is not A2's: NOT_RUN before any command.
        status, results, process, row, agents, _ = self.a8_run(ready=a8_ready(pid=32))
        self.assertEqual((status, process.sent), ('NOT_RUN', ['end']))
        self.assertIn("Precondition: the agent's app is not A2's launch", results[0]['reason'])
        # A slow agent start leaves no time for R1: the case stays within its bound, says so and restores the minimized window.
        status, results, process, row, _, _ = self.a8_run(late=20.0)
        self.assertEqual(status, 'NOT_RUN')
        self.assertEqual(results[0]['reason'], 'R1: the case would pass its 90 s bound in R1, so the phases from there on were not judged')
        self.assertEqual(self.actions(process), ['close', 'launch', 'minimize', 'state', 'restore', 'end'])
        self.assertEqual((results[0]['finalWindow'], results[0]['windowLeft']), ({'pid': 31, 'visible': True, 'iconic': False, 'class': 'Tauri Window'}, 'shown'))
        self.assertLessEqual(row['final']['repairs'][0]['answered'], a8_window.CASE_SECONDS - a8_window.END_RESERVE + row['idleWaitedSeconds'])
        # Three seconds later the phases stop before M1, whose command, settle and window could not end in time.
        status, results, process, row, _, _ = self.a8_run(late=23.0)
        self.assertEqual((status, self.actions(process)), ('NOT_RUN', ['close', 'launch', 'state', 'end']))

    def test_the_bounds_keep_the_case_within_its_time(self):
        # The worst case of every wait: the ready answer, each phase with its command's bound, the state read, the end and
        # the agent's exit with a kill; and the idle waits, at most IDLE_WAIT_SECONDS in all.
        budget = a8_decision.TIMEOUTS['ready'] + a8_decision.PLAN[0][3]
        for name, kind, command, seconds in a8_decision.PLAN[1:]:
            budget += a8_decision.TIMEOUTS[command] + (a8_decision.SETTLE if kind == 'hidden' else 0) + seconds
        self.assertEqual(a8_window.END_RESERVE, a8_decision.TIMEOUTS['end'] + a8_window.CLOSE_SECONDS + a8_window.KILL_SECONDS)
        self.assertGreater(budget + a8_decision.TIMEOUTS['state'] + a8_window.END_RESERVE, a8_window.CASE_SECONDS)  # so the deadline checks matter
        self.assertGreater(a8_window.AGENT_SECONDS, a8_window.CASE_SECONDS + a8_decision.IDLE_WAIT_SECONDS)  # the agent outlives every driver wait
        self.assertEqual(inspect.signature(common.LineProcess.close).parameters['timeout'].default, 20)
        self.assertIn('self.child.wait(timeout=5)', inspect.getsource(common.LineProcess.close))  # KILL_SECONDS
        for late in (0.0, 10.0, 20.0, 30.0):
            clock_end = self.a8_run(late=late)[5]
            self.assertLessEqual(clock_end, a8_window.CASE_SECONDS, late)
        # Unanswered commands use their whole bounds, the repairs included.
        for drop in (('restore',), ('launch',), ('close', 'state', 'end'), ('idle',)):
            for late in (0.0, 15.0):
                self.assertLessEqual(self.a8_run(drop=drop, late=late)[5], a8_window.CASE_SECONDS, (drop, late))
        # A user active at any point adds at most the idle budget.
        for begin in (1000.0, 1015.0, 1030.0, 1045.0, 1060.0):
            for late in (0.0, 15.0):
                elapsed = self.a8_run(inputs=[begin + k for k in range(0, 400, 3)], late=late)[5]
                self.assertLessEqual(elapsed, a8_window.CASE_SECONDS + a8_decision.IDLE_WAIT_SECONDS, (begin, late))

    def test_post_function_changes_require_review(self):
        sources = validate.helpers()
        file = validate.WINDOW_POST_FILE
        original = sources[file]
        self.assertFalse(validate.scan_window_posts(sources))
        sources[file] = original.replace("$row.actedMs=(Acted)", "$row.actedMs=0", 1)
        self.assertTrue(validate.scan_window_posts(sources))

    def test_window_agent_checks_before_every_post_and_never_stops_a_process(self):
        text = (BASE / 'native-window.ps1').read_text()
        block = text[text.index('# A8 (1.0.1, issue #678): one long-lived helper.'):]  # the agent, after the checks and the type
        code = '\n'.join(line.split('#', 1)[0] for line in text.splitlines())
        for verb in ('Stop-Process', '.Kill(', 'Start-Process', 'Remove-Item', 'Set-ItemProperty', 'New-ItemProperty', 'SendMessage', 'SendInput'):
            self.assertNotIn(verb, code)
        self.assertIn("if ($WaitSeconds -lt 30 -or $WaitSeconds -gt 240) {throw 'WaitSeconds out of range'}", block)
        self.assertLessEqual(a8_window.AGENT_SECONDS, 240)
        # Every answer carries the number of the command it answers and the agent's stopwatch.
        say = block[block.index('function Say($row)'):block.index('$apps=@(')]
        for part in ('$row.ms=', '$row.n=$n'):
            self.assertIn(part, say)
        self.assertLess(block.index('$n=0'), block.index('function Say($row)'))
        # The user-idle check: the same 30 s as the driver's, read-only, and an unreadable time refuses.
        self.assertIn('$idleNeedMs=%d' % (a8_decision.IDLE_SECONDS * 1000), block)
        idle = block[block.index('function User-Active'):block.index('function Acted')]
        for part in ('[S7OwnedWindow]::IdleMilliseconds()', '$row.idleMs -lt 0', '$row.refused=', '$row.idleMs -lt $idleNeedMs', '$row.userActive=$true'):
            self.assertIn(part, idle)
        apps = block[block.index('$apps=@('):block.index('$app=$apps[0]')]
        for part in ('$_.stdout', '-not $_.purpose', '[string]::Equals([string]$_.executable,$exe', '(Same $_)', '$apps.Count -ne 1'):
            self.assertIn(part, apps)
        main = block[block.index('$main=@('):block.index('$ready=@{')]
        for part in ("$_.class -ceq 'Tauri Window'", "($_.title -ceq 'Devbox' -or $_.title -ceq 'devbox')", '$_.visible', '-not $_.iconic', '-not $_.owned', '0x00C00000', '0x00000080'):
            self.assertIn(part, main)
        self.assertIn('if ($main.Count -ne 1)', block)
        owned = block[block.index('function Not-Owned'):block.index('function Wait-State')]
        for part in ('(Same $app)', '$state.pid -eq 0', '$state.pid -ne [long]$app.pid', "$state.class -cne 'Tauri Window'"):
            self.assertIn(part, owned)
        post = block[block.index('function Post-Command'):block.index('function Launch-Again')]
        for call in ('[S7OwnedWindow]::Close($hwnd)', '[S7OwnedWindow]::Minimize($hwnd)', '[S7OwnedWindow]::Restore($hwnd)'):
            self.assertLess(post.index('$why=Not-Owned $row.before'), post.index(call))
            self.assertLess(post.index('if ($why) { $row.gone=$true'), post.index(call))
            self.assertLess(post.index('if ($why) { $row.gone=$true'), post.index('if (User-Active $row) { return $row }'))
            self.assertLess(post.index('if (User-Active $row) { return $row }'), post.index(call))
            self.assertLess(post.index(call), post.index('$row.actedMs=(Acted)'))
        self.assertLess(post.index("$_.class -ceq 'tray_icon_app'"), post.index('$row.before=Window-State'))
        self.assertIn("else { $row.refused='Not a window command'; return $row }", post)
        self.assertIn('Wait-State $want 1500', post)
        launch = block[block.index('function Launch-Again'):block.index('$ready.ok=$true')]
        order = [launch.index(part) for part in ('$why=Not-Owned $row.before', '$null=Check-Exe $native', 'if (User-Active $row) { return $row }',
                                                  '$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=$null', 'Invoke-OwnedHandover', '$row.actedMs=(Acted)',
                                                  "purpose='second-launch'", 'Save-Native $native', '} 2000', '$row.idleAfterMs=')]
        self.assertEqual(order, sorted(order))
        self.assertIn('} finally {$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=$old;$env:DEVBOX_UPDATE_FIXTURE=$oldFixture}', launch)
        # A real bound on each stdin read: a StreamReader over the raw stream, never Console.In (synchronous on .NET Framework).
        self.assertNotIn('[Console]::In', text)
        loop = block[block.index('$stdin=New-Object IO.StreamReader([Console]::OpenStandardInput())'):]
        for part in ('$read=$stdin.ReadLineAsync()', '$read.Wait($left)', "if ($null -eq $line) { break }",
                     "Say @{event='unknown';refused='Unknown command'}; break", "elseif ($name -eq 'idle') { Say @{event='idle';idleMs=[S7OwnedWindow]::IdleMilliseconds()} }"):
            self.assertIn(part, loop)
        self.assertLess(loop.index("if ($null -eq $line) { break }"), loop.index('$n++'))
        self.assertLess(loop.index('$n++'), loop.index("if ($name -eq 'end')"))
        self.assertEqual(set(re.findall(r"\$name -eq '([a-z]+)'", loop)), set(a8_window.COMMANDS))

    def test_window_agent_keeps_the_lifecycle_checks_line_for_line(self):
        """The agent left native-lifecycle.ps1 with the checks it needs, byte for byte: the ownership checks through Check-Exe,
        Same, Load-Launcher and the installed executable's check, before the type and the agent; its parameters keep their types."""
        lifecycle = (BASE / 'native-lifecycle.ps1').read_text()
        window = (BASE / 'native-window.ps1').read_text()
        end = lambda text, head: text.index('\n}\n', text.index(head)) + 3
        parts = [lifecycle[lifecycle.index("$ErrorActionPreference='Stop'"):lifecycle.index('# Tauri NSIS writes')],
                 lifecycle[lifecycle.index('function Same($record) {'):end(lifecycle, 'function Same($record) {')],
                 lifecycle[lifecycle.index('# D3: the one launcher'):end(lifecycle, 'function Load-Launcher {')],
                 '$native=Get-Content -LiteralPath $nativeFile -Raw -Encoding UTF8 | ConvertFrom-Json\n$exe=Check-Exe $native\n']
        for part in parts:
            self.assertEqual((lifecycle.count(part), window.count(part)), (1, 1), part[:60])
        order = [window.index(part) for part in parts] + [window.index("Add-Type -TypeDefinition @'"), window.index('$clock=[Diagnostics.Stopwatch]::StartNew()')]
        self.assertEqual(order, sorted(order))
        self.assertTrue(window.startswith('param(\n  [string]$Ownership, [string]$HelperRoot, [int]$WaitSeconds=0\n)\n'))
        for param in ('[string]$Ownership', '[string]$HelperRoot', '[int]$WaitSeconds=0'):
            self.assertIn(param, lifecycle[:lifecycle.index('\n)\n')])
        self.assertNotIn('window-agent', lifecycle)
        self.assertNotIn('S7OwnedWindow', lifecycle)
        # CONVENTIONS: a file this change made or grew stays within 600 lines.
        for name in ('a8_window.py', 'a8_decision.py', 'native-window.ps1', 'native-lifecycle.ps1'):
            self.assertLessEqual(len((BASE / name).read_text().splitlines()), 600, name)

    def test_window_type_and_launcher(self):
        text = (BASE / 'native-window.ps1').read_text()
        self.assertEqual(sorted(line.strip() for line in text.splitlines() if 'PostMessage' in line), sorted(validate.WINDOW_POST_LINES))
        window_type = text[text.index("Add-Type -TypeDefinition @'"):text.index("\n'@\n")]
        self.assertEqual(set(re.findall(r'0x[0-9A-Fa-f]+', window_type)), {'0x0010', '0x0112', '0xF020', '0xF120'})
        self.assertEqual(set(re.findall(r'0x[0-9A-Fa-f]+', text.replace(window_type, ''))), {'0x00C00000', '0x00000080'})  # the agent's style bits
        for name in ('SendMessage', 'SendInput', 'SetForegroundWindow', 'keybd_event', 'mouse_event', 'PostThreadMessage', 'SendNotifyMessage', 'ShowWindow'):
            self.assertNotIn(name, text)
        self.assertIn('public static long IdleMilliseconds() {', text)
        self.assertIn('[DllImport("user32.dll")] static extern bool GetLastInputInfo(ref LastInput info);', text)
        sources = validate.helpers()
        self.assertEqual((validate.scan_window_posts(sources), validate.scan_user32(sources), validate.scan_forbidden(sources)), ([], [], []))
        lifecycle = sources['native-lifecycle.ps1']
        moved = text.replace("  if (User-Active $row) { return $row }\n  if ($name -eq 'close')", "  if ($name -eq 'close')", 1)
        self.assertNotEqual(moved, text)
        for name, change in (('native-window.ps1', text.replace('0xF020', '0xF060')), ('native-window.ps1', '# nothing\n'),
                             ('native-observe.ps1', sources['native-observe.ps1'] + '\n# PostMessage\n'), ('a8_window.py', '# PostMessage\n'),
                             # the posts are called from Post-Command only, each once, after both guards; the type is named in this file only
                             ('native-observe.ps1', sources['native-observe.ps1'] + '\n$c=[S7OwnedWindow]::Restore($hwnd)\n'),
                             ('native-lifecycle.ps1', lifecycle + '\n$c=[S7OwnedWindow]::Close($hwnd)\n'),
                             ('native-lifecycle.ps1', lifecycle + '\n# S7OwnedWindow\n'),
                             ('native-window.ps1', text + '\n$c=[S7OwnedWindow]::Close($hwnd)\n'),
                             ('native-window.ps1', moved),
                             ('a8_window.py', '# S7OwnedWindow\n')):
            self.assertTrue(validate.scan_window_posts(dict(sources, **{name: change})), name)
        # Only the allowed user32 imports, under their own names (an EntryPoint may not rename another function).
        for line in ('[DllImport("user32.dll")] static extern bool SetCursorPos(int x,int y);',
                     '[DllImport("user32.dll",EntryPoint="BlockInput")] static extern bool IsIconic(IntPtr window);',
                     '[DllImport(\n"user32.dll")] static extern bool IsIconic(IntPtr window);',
                     '[DllImport("user32")] static extern bool SetCursorPos(int x,int y);',
                     '[DllImport("USER32.DLL")] static extern bool SetCursorPos(int x,int y);',
                     '[DllImport( @"User32.dll" )] static extern bool IsIconic(IntPtr window);'):
            self.assertTrue(validate.scan_user32(dict(sources, **{'native-window.ps1': text + line + '\n'})), line)
        for needle in ('PostThreadMessage', 'SendNotifyMessage', 'SendInput', 'SetForegroundWindow', 'CloseMainWindow', 'ShowWindow', 'SetWindowPos',
                       'SetActiveWindow', 'BringWindowToTop', 'SendKeys', 'AppActivate', 'BroadcastSystemMessage', 'keybd_event', 'SendMessage'):
            self.assertTrue(validate.scan_forbidden({'x.ps1': needle}), needle)
        launcher = (BASE / 'process-launch.ps1').read_text()
        self.assertIn('public static long[] Handover(string executable,string arguments,string stdout,string stderr,int wait) {', launcher)
        self.assertEqual(launcher.count('return Launch(executable,arguments,stdout,stderr,wait,false);'), 1)
        self.assertEqual(launcher.count('return Launch(executable,arguments,stdout,stderr,wait,true);'), 1)
        self.assertIn('code=(stopLate&&TerminateProcess(info.process,1)&&WaitForSingleObject(info.process,10000)==0)?-2:-1;', launcher)
        self.assertIn('[S7OwnedProcessLauncher]::Handover($Executable,$Arguments,$StandardOutput,$StandardError,$WaitMilliseconds)', launcher)
        self.assertNotIn('Stop-Process', launcher)
