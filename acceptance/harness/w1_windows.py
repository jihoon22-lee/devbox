"""W1 acceptance rows on the installed app."""
import base64
import os
import sqlite3
import time
from common import dump, ensure_trust, identity_gone, identity_states, ps_command, redact_text, require_lock, trust_context
from pathlib import Path
from fixture import W1_EDITED_SERVICE, p_win_toml
from w1_observe import (
    Background, ConsoleWatch, ControlWatch, LIVE, ORPHAN_SECONDS, PhaseWatch, TIMEOUTS,
    WATCH, accept_db, control_dir, drvfs, exit_code, first_of, ga_verdict, held_attempt, holder_proof, log_epoch, na_verdict, open_ro,
    phase_evidence, probe_starts, read_phase, run_token, service_copies_closed, spaced,
)



def holder_process_matches(holder, assigned, control):
    """The process must be the bootstrap's child, running the holder for these exact private paths.
    Return one boolean. Never export the process command line or inspect unrelated PIDs."""
    nonce = holder['nonce']
    prefix = control + '\\' + nonce
    values = (assigned['jobName'], nonce, prefix + '.holder-ready', prefix + '.emptied.json')
    line = '$devboxInput=' + ','.join("'" + base64.b64encode(v.encode()).decode('ascii') + "'" for v in values)
    script = r"""
$p=Get-CimInstance Win32_Process -Filter 'ProcessId=%d' -ErrorAction Stop
$ok=$false
if($p -and $p.ParentProcessId -eq %d -and $p.SessionId -eq %d -and
   $p.ExecutablePath -eq (Join-Path ([Environment]::SystemDirectory) 'WindowsPowerShell\v1.0\powershell.exe') -and
   $p.CommandLine -cmatch ' -NoProfile -NonInteractive -EncodedCommand ([a-zA-Z0-9+/=]+)$') {
  $body=[Text.Encoding]::Unicode.GetString([Convert]::FromBase64String($Matches[1]))
  $ok=$body.StartsWith(("%s" + [char]10),[StringComparison]::Ordinal)
}
@{matches=$ok}|ConvertTo-Json -Compress
""" % (holder['pid'], assigned['pid'], holder['sessionId'], line.replace('$', '`$'))
    return ps_command(script).get('matches') is True


class W1:
    def __init__(self, rpc, load, record, evidence, win, answers, probe_marker, commit, clock=time):
        self.rpc, self.load, self.record_case, self.win, self.answers = rpc, load, record, win, answers
        self.probe_marker, self.commit, self.clock = probe_marker, commit, clock
        self.evidence = Path(evidence)
        self.cases = self.evidence / 'cases'
        self.cases.mkdir(mode=0o700, exist_ok=True)
        self.runs = {}
        self.project_id = None
        self.consoles = None
        self.console_error = None

    def finish(self, case, status, row, reason=None, partial=None):
        dump(self.cases / (case + '.json'), {'case': case, 'status': status, 'reason': reason, **row})
        self.record_case(case, status, ['cases/' + case + '.json'] + (['console-windows-samples.json'] if case == 'W1-F' else []), reason,
                         partial=partial, surface='installed-native')

    def prepare(self):
        m = self.load()
        known = (m.get('projectIdByName') or {}).get('P-WIN')
        self.project_id = known or self.rpc('projects.add', {'path': m['projectPaths']['P-WIN']})['id']
        return self.approve()

    def approve(self):
        """Item 5: the run context exactly as the app sends it (useRunActions.tsx:35) and the app's ensure() rule. W1 asks
        before the start, not on a trust error as the app's withTrust does, to record the run definitions (W1-E)."""
        return ensure_trust(self.rpc, trust_context(self.project_id, 'run'))

    def start(self, def_id):
        """runtime.start on a thread (it can await the holder); the run is discovered and recorded at once."""
        sent = self.clock.monotonic()
        call = Background(lambda: self.rpc('runtime.start', {'projectId': self.project_id, 'id': def_id}))
        deadline = sent + TIMEOUTS['start']
        run = None
        while run is None:
            items = self.rpc('runtime.runs', {'projectId': self.project_id, 'limit': 100}).get('items') or []
            known = {r['id'] for rows in self.runs.values() for r in rows}
            fresh = [r for r in items if r.get('defId') == def_id and r.get('id') not in known]
            if fresh:
                run = fresh[0]
            elif call.done.is_set() and call.error:
                return {'defId': def_id, 'sent': sent, 'call': call, 'run': None, 'error': call.error}
            elif self.clock.monotonic() >= deadline:
                raise TimeoutError('Owned run %s not visible within %d s' % (def_id, TIMEOUTS['start']))
            else:
                self.clock.sleep(0.1)
        self.runs.setdefault(def_id, []).append(run)
        return {'defId': def_id, 'sent': sent, 'call': call, 'run': run, 'runId': run['id']}

    def detail(self, run_id):
        return self.rpc('runtime.get', {'runId': run_id})['run']

    def watch(self, started):
        """Wait for windows.directory, then list its control dir every 100 ms."""
        deadline = started['sent'] + TIMEOUTS['assignedBound']
        while True:
            directory = control_dir(self.detail(started['runId']), self.load()['windowsRoot'])
            if directory is not None:
                return ControlWatch(directory, self.clock)
            if self.clock.monotonic() >= deadline:
                raise TimeoutError('runtime.get gave no owned Windows copy directory')
            self.clock.sleep(0.1)

    def until(self, run_id, done, timeout):
        rows, deadline = [], self.clock.monotonic() + timeout
        while True:
            detail = self.detail(run_id)
            rows.append({'t': round(self.clock.monotonic(), 3), 'state': detail.get('state'), 'exit': detail.get('exit')})
            if done(detail) or self.clock.monotonic() >= deadline:
                return detail, rows
            self.clock.sleep(0.2)

    # --- (가)(나) and (사) -------------------------------------------------------------------------
    def ab_part(self, def_id, db, timeout, sample_for=0):
        """One W1-AB part (Ruling 147): the run's states (every 500 ms for sample_for seconds after the send, then until it
        ends), its attempt phases (PhaseWatch) and, up to closedAfterEnd after it ends, its receipt and a closed phase. Only
        this run's nonce counts: every run of the owned copy shares the control dir."""
        started = self.start(def_id)
        watch = self.watch(started)
        run_id = started['runId']
        phases = PhaseWatch(lambda: watch.nonce_for(run_id), lambda nonce: read_phase(db, nonce), self.clock)
        try:
            running = []
            while self.clock.monotonic() - started['sent'] < sample_for:
                detail = self.detail(run_id)
                running.append({'t': round(self.clock.monotonic(), 3), 'state': detail.get('state')})
                self.clock.sleep(0.5)
            final, rows = self.until(run_id, lambda d: d.get('state') not in LIVE, timeout)
            deadline = self.clock.monotonic() + TIMEOUTS['closedAfterEnd']
            while (first_of(watch, 'emptied.json', watch.nonce_for(run_id)) is None or not phases.saw('closed')) and self.clock.monotonic() < deadline:
                self.clock.sleep(0.1)
        finally:
            phase_rows = phases.result()  # no DB reader outlives its part, also when the part raised
            watch.stop.set()
        nonce = watch.nonce_for(run_id)
        mine = lambda kind: first_of(watch, kind, nonce)
        return {'runId': run_id, 'sent': started['sent'], 'nonce': nonce, 'running': running, 'final': final, 'rows': rows, 'phases': phase_rows,
                'control': watch.result(started['sent']), 'startRef': mine('holder-ready') or mine('assigned.json'), 'assigned': mine('assigned.json'),
                'emptied': mine('emptied.json'), 'deny': mine('closed.json')}

    def ab_g(self, selected):
        """W1 (가)(나) and (사). Ruling 147: <nonce>.closed.json is the product's deny-execution marker (revoke_attempt,
        windows_observation.rs:302-319), never a committed attempt's close; that is the DB phase `closed`
        (store::observed_closed, :505-514), after the receipt (<nonce>.emptied.json)."""
        db = accept_db(self.load())
        a = self.ab_part('s7w1a', db, ORPHAN_SECONDS + TIMEOUTS['closedAfterEnd'] + 30, sample_for=ORPHAN_SECONDS - 3)
        ga = ga_verdict(a['running'] + a['rows'], a['phases'], a['startRef'], a['emptied'], a['deny'], a['final'])
        b = self.ab_part('s7w1b', db, 120)
        nb = na_verdict(b['phases'], b['emptied'], b['deny'], b['final'])
        row = {'ga': {'runId': a['runId'], 'whileRunning': a['running'], 'final': a['final'], 'states': a['rows'][-50:], 'control': a['control'],
                      'nonce': a['nonce'], 'verdict': ga, **phase_evidence(a['phases'])},
               'na': {'runId': b['runId'], 'final': b['final'], 'states': b['rows'][-50:], 'control': b['control'],
                      'nonce': b['nonce'], 'verdict': nb, **phase_evidence(b['phases'])},
               'parts': {'ga': ga['pass'], 'na': nb['pass']}}
        if 'W1-AB' in selected:
            failed = ['%s (%s)' % (part, ','.join(name for name, ok in verdict.items() if name != 'pass' and not ok))
                      for part, verdict in (('ga', ga), ('na', nb)) if not verdict['pass']]
            self.finish('W1-AB', 'FAIL' if failed else 'PASS', row, 'Failed parts: ' + ','.join(failed) if failed else None)
        if 'W1-G' in selected:
            delay = None if a['assigned'] is None else round(a['assigned'] - a['sent'], 3)
            ok = delay is not None and delay < TIMEOUTS['assigned']
            self.finish('W1-G', 'PASS' if ok else 'FAIL', {'assignedAfterSendSeconds': delay, 'runId': a['runId']},
                        None if ok else 'assigned.json did not appear within 35 s of the cold runtime.start send')
        return a['control']

    # --- (마) --------------------------------------------------------------------------------------
    def await_services_closed(self):
        # Keep the stop/edit/restart sequence immediate. Wait only at the end,
        # once the second service is stopped. No child processes are killed here.
        run_ids = [r['id'] for r in self.runs['s7w1e']]
        deadline = self.clock.monotonic() + 85
        db = accept_db(self.load())
        while self.clock.monotonic() < deadline:
            if service_copies_closed(db, run_ids):
                return True
            self.clock.sleep(0.5)
        return False

    def e(self, selected):
        first = self.start('s7w1e')
        detail, _ = self.until(first['runId'], lambda d: d.get('state') == 'running' or d.get('state') not in LIVE, 60)
        stop = self.rpc('runtime.stop', {'runId': first['runId']})
        self.commit(p_win_toml(W1_EDITED_SERVICE))
        trust = self.approve()
        second = self.start('s7w1e')
        detail2, _ = self.until(second['runId'], lambda d: d.get('state') == 'running' or d.get('state') not in LIVE, 60) if second.get('run') else (None, [])
        busy = (second.get('error') or {}).get('code')
        ok = bool(second.get('run')) and (detail2 or {}).get('state') == 'running' and not busy
        row = {'first': {'runId': first['runId'], 'state': detail.get('state'), 'stop': stop}, 'trust': trust,
               'second': {'runId': second.get('runId'), 'state': (detail2 or {}).get('state'), 'error': second.get('error')}}
        if 'W1-E' in selected:
            reason = None if ok else 'The second runtime.start did not return a running run'
            if 'W1-F' not in selected:
                if second.get('runId'):
                    self.rpc('runtime.stop', {'runId': second['runId']})
                row['copiesClosed'] = self.await_services_closed()
                if not row['copiesClosed']:
                    ok, reason = False, 'Stopped service copy release not confirmed'
            self.finish('W1-E', 'PASS' if ok else 'FAIL', row, reason)
        return second.get('runId')

    # --- (바) --------------------------------------------------------------------------------------
    def f(self, service_run):
        u = self.start('s7w1u')
        watch_u = self.watch(u)
        final_u, _ = self.until(u['runId'], lambda d: d.get('state') not in LIVE, 120)
        found = self.rpc('logs.search', {'sources': [{'kind': 'run', 'runId': u['runId']}], 'query': '한글 s7', 'regex': False, 'limit': 10})
        hits = found.get('items') or []
        exact = [h for h in hits if str(h.get('text', '')).rstrip('\r\n') == '한글 s7']
        x = self.start('s7w1x')
        final_x, _ = self.until(x['runId'], lambda d: d.get('state') not in LIVE, 120)
        stopped = None
        if service_run:
            self.rpc('runtime.stop', {'runId': service_run})
            stopped, _ = self.until(service_run, lambda d: d.get('state') not in LIVE, 60)
        copies_closed = self.await_services_closed()
        files = watch_u.result(u['sent'])
        consoles = self.consoles.result() if self.consoles else {'samples': 0, 'part': None, 'newWindows': [],
                                                                  'error': self.console_error or 'The console watcher did not start'}
        dump(self.evidence / 'console-windows-samples.json', consoles)
        times = [log_epoch(h.get('ts')) for h in exact]
        first_line = min(times) if times and None not in times else None
        nonce = watch_u.nonce_for(u['runId'])
        assigned = next((f['mtime'] for f in files['files'] if f['nonce'] == nonce and f['kind'] == 'assigned.json'), None)
        parts = {'a': consoles['part'], 'copiesClosed': copies_closed,  # I3: console_part()
                 'b': bool(exact) and exit_code(final_x) == 7 and (stopped is None or stopped.get('state') == 'stopped') and assigned is not None,
                 # assigned.json before the first output line; not run when the log time is not ISO-8601
                 'order': None if first_line is None or assigned is None else assigned <= first_line}
        row = {'u': {'runId': u['runId'], 'final': final_u, 'hits': len(hits), 'exactHits': len(exact), 'control': files, 'firstLineEpoch': first_line},
               'x': {'runId': x['runId'], 'final': final_x}, 'serviceStopped': stopped, 'newConsoleWindows': consoles.get('newWindows'),
               'consoleSamples': consoles['samples'], 'achievedIntervalMs': consoles.get('achievedIntervalMs'), 'parts': parts}
        failed = [k for k, v in parts.items() if v is False]
        if failed:
            self.finish('W1-F', 'FAIL', row, 'Failed parts: ' + ','.join(failed))
        elif parts['a'] is None:
            self.finish('W1-F', 'NOT_RUN', row, 'W1-F (a) not proven: the console watcher did not keep the %d ms bound to the end (achieved %s ms, '
                        '%s skipped, alive at end %s%s)' % (WATCH['boundMs'], consoles.get('achievedIntervalMs'), consoles.get('skipped'),
                                                           consoles.get('aliveAtEnd'), '; ' + consoles['error'] if consoles.get('error') else ''),
                        partial=[k for k, v in parts.items() if v])
        elif parts['order'] is None:
            self.finish('W1-F', 'NOT_RUN', row, 'The log line time is not ISO-8601; assigned-before-output was not checked', partial=['a', 'b'])
        else:
            self.finish('W1-F', 'PASS', row)

    # --- (아) --------------------------------------------------------------------------------------
    def h(self):
        started = self.start('s7w1h')
        run_id = started['runId']
        watch = self.watch(started)
        row = {'runId': run_id, 'releaseSeconds': None}
        starts = []
        child_identity = None
        try:
            deadline = self.clock.monotonic() + TIMEOUTS['probeWatch']
            db = accept_db(self.load())
            while self.clock.monotonic() < deadline:
                detail = self.detail(run_id)
                attempt_id = detail.get('attemptId')
                nonce = watch.nonce_for(run_id)
                if (attempt_id and nonce and detail.get('state') == 'exited' and exit_code(detail) == 0
                        and held_attempt(db, run_id, attempt_id, nonce)):
                    break
                self.clock.sleep(0.25)
            else:
                raise ValueError('no exclusive sealed Windows reader')
            root = self.load()['windowsRoot']
            run_token(root)
            if (detail.get('id') != run_id or detail.get('defId') != 's7w1h'
                    or control_dir(detail, root) != watch.directory):
                raise ValueError('mismatched Windows task')
            proof = holder_proof(watch.directory, run_id, detail.get('attemptId'))
            if proof is None:
                raise ValueError('ambiguous or missing holder')
            assigned, holder, child = proof
            child_identity = [('child', child['pid'], child['creationTime'])]
            row['child'] = child
            if nonce != holder['nonce']:
                raise ValueError('observed assignment changed')
            seconds = int(deadline - self.clock.monotonic())
            if seconds < 1:
                raise ValueError('no time left for the held probes')
            samples = self.win.console_windows(run_token(root), self.probe_marker, seconds)
            starts = probe_starts(samples['probes'])
            row['probeSamples'] = samples['samples']
            if not held_attempt(db, run_id, attempt_id, nonce):
                raise ValueError('sealed reader changed while sampling')
            control = detail['windows']['directory'][:-len('\\files')] + '\\control'
            if (identity_states(child_identity).get('child') != 'alive'
                    or not holder_process_matches(holder, assigned, control)
                    or holder_proof(watch.directory, run_id, detail.get('attemptId')) != proof
                    or read_phase(db, nonce) != 'committed'):
                raise ValueError('holder ownership or committed phase not proved')
            row.update(nonce=nonce, holder=holder)
            row['stop'] = self.win.stop_exact('w1-holder', holder['pid'], holder['creationTime'])
            if row['stop'].get('result') != 'stopped':
                raise ValueError('exact holder stop not confirmed')
            stopped_at = self.clock.monotonic()
            while self.clock.monotonic() - stopped_at <= TIMEOUTS['releaseBound']:
                phase = read_phase(db, nonce)
                if os.path.lexists(watch.directory / (nonce + '.closed.json')) or phase not in ('committed', 'closed'):
                    raise ValueError('denied or unknown attempt')
                if phase == 'closed':
                    row['releaseSeconds'] = round(self.clock.monotonic() - stopped_at, 3)
                    break
                self.clock.sleep(0.1)
            row['final'] = self.detail(run_id).get('state')
        except (OSError, ValueError, sqlite3.Error, RuntimeError) as error:
            row['proofError'] = type(error).__name__
        finally:
            row['control'] = watch.result(started['sent'])
            # The child is read-only to this harness. Even a failed stop waits for
            # natural exit; its own 300 s safety timeout bounds the wait.
            if child_identity:
                limit = started['sent'] + TIMEOUTS['assignedBound'] + 310
                while True:
                    row['childExit'] = identity_states(child_identity).get('child')
                    if identity_gone(row['childExit']) or self.clock.monotonic() >= limit:
                        break
                    self.clock.sleep(3)
        ok_a, gaps = spaced(starts)
        release = row['releaseSeconds']
        parts = {'a': ok_a, 'b': 'proofError' not in row and release is not None and 0 <= release <= TIMEOUTS['release'],
                 'childExited': identity_gone(row.get('childExit'))}
        row.update(probeStarts=len(starts), probeGaps=gaps, parts=parts)
        self.finish('W1-H', 'PASS' if all(parts.values()) else 'FAIL', row, None if all(parts.values()) else 'Failed parts: ' + ','.join(
            k for k, v in parts.items() if not v))

    def run(self, selected):
        require_lock()
        if 'W1-D' in selected:
            import evidence
            reason = evidence.ROW_TEXT['W1-D.default'] if self.answers.get('Q4') is not True else (
                'W1 (다): Q4 is yes, but the run may not install the .NET SDK (validate forbids installer commands) and this row '
                'has no reviewed helper; NOT_RUN.')
            self.record_case('W1-D', 'NOT_RUN', [], reason)
        wanted = [c for c in ('W1-AB', 'W1-G', 'W1-F', 'W1-E', 'W1-H') if c in selected]
        if not wanted:
            return
        self.prepare()
        if 'W1-F' in wanted:
            self.start_consoles()
        try:
            if {'W1-AB', 'W1-G'} & set(wanted):
                self.ab_g(selected)
            # Measure the single held task before any long-lived W1-E service.
            if 'W1-H' in wanted:
                self.h()
            service = self.e(selected) if {'W1-E', 'W1-F'} & set(wanted) else None
            if 'W1-F' in wanted:
                self.f(service)
        finally:
            if self.consoles is not None:
                self.consoles.close()  # never left running past W1-F, also when an earlier row failed

    def start_consoles(self):
        """I3: W1-F's one watcher, started once, before the first W1 run, and proven to sample (its baseline)."""
        self.consoles, self.console_error = None, None
        try:
            self.consoles = ConsoleWatch(self.win.console_watch(run_token(self.load()['windowsRoot']), WATCH['seconds']))
        except Exception as error:
            self.console_error = '%s: %s' % (type(error).__name__, redact_text(str(error), 300))
