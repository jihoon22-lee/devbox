"""S7 daemon rows (changes §8.2): C1, CS3, CS4, CS5 (Linux check), SV1, NT1, CL1-CL3, CS10 (file part), N1-ACCEPT.

Every call goes through the owned RPC (`rpc`, authorized against the on-disk manifest), the owned
accept setup/doctor (`daemon`, wsl_daemon) or, in Windows flows only, an injected `win` object the
driver builds from its native helpers. This module names no native script and starts no Windows
program itself. CL rows use the `s7-shell` profile (bash, hooks none): no prompt reaches a tool.
"""
import daemon_case_helpers
import json
import os
import re
import subprocess
import time
from agents_live import text_for
from common import dump, ensure_trust, redact_text, require_lock, trust_context, with_trust
from daemon_case_helpers import (
    Background, LIVE, POLL, SKIPPED, error_code, git_owned, run_unit_state, sha256, unit_ids,
)
from daemon_close_rows import CloseRows
from installed_binary import installed_binary
from pathlib import Path


NOTICE_LINES = ('Copyright (c) 2015, NAVER Corporation (https://www.navercorp.com), with Reserved Font Name D2Coding.',
                'SIL OPEN FONT LICENSE Version 1.1 - 26 February 2007')


class DaemonRows(CloseRows):
    def __init__(self, rpc, load, record, evidence, flow, daemon=None, win=None, pane=None, counter=None, clock=time, home=None, worktree=None):
        self.rpc, self.load, self.record_case, self.evidence, self.flow = rpc, load, record, Path(evidence), flow
        self.daemon, self.win, self.pane, self.clock = daemon, win, pane, clock
        self.counter = counter or iter(range(500, 1000)).__next__
        self.home = Path(home) if home else Path.home()
        self.worktree = worktree
        self.cases = self.evidence / 'cases'
        self.cases.mkdir(mode=0o700, exist_ok=True)

    # --- shared helpers -------------------------------------------------------------------------
    def finish(self, case, status, row, reason=None, partial=None, failure=None):
        dump(self.cases / (case + '.json'), {'case': case, 'status': status, 'reason': reason, **row})
        details = {'surface': 'installed-native' if self.win else 'wsl-artifact'}
        self.record_case(case, status, ['cases/' + case + '.json'], reason, partial=partial, failure=failure, **details)

    def windows_half(self, row_key=None):
        import evidence
        text = evidence.reason('R-IOP½')
        return text + (' (' + evidence.ROW_TEXT[row_key] + ')' if row_key else '')

    def project(self, name):
        m = self.load()
        known = (m.get('projectIdByName') or {}).get(name)
        return known or self.rpc('projects.add', {'path': m['projectPaths'][name]})['id']

    def ensure(self, row, context):
        """Fix round 1 item 5: one preview (and approval) per action, right before it, with the app's params
        (common.trust_context, common.ensure_trust). The rows are kept in the case's `trust` list."""
        result = ensure_trust(self.rpc, context)
        if row is not None:
            row.setdefault('trust', []).append(result)
        return result

    def info(self, timeout=POLL['info']):
        """Poll system.info until it answers (a restarted daemon may take a moment)."""
        deadline = self.clock.monotonic() + timeout
        while True:
            try:
                return self.rpc('system.info', {})
            except Exception as error:
                if self.clock.monotonic() >= deadline:
                    return {'error': str(error)[:300]}
                self.clock.sleep(1)

    def shell_task(self, case, project_name, row=None):
        """An s7-shell task, returned once the product has prepared its folder (see prepared())."""
        project_id = self.project(project_name)
        index = self.counter()
        worktree = True
        self.ensure(row, trust_context(project_id, 'create', worktree=worktree))
        task = self.rpc('agents.create', {'projectId': project_id, 'title': 's7-%s-%d' % (case.lower(), index), 'profile': 's7-shell',
                                          'worktree': worktree, 'prompt': text_for(self.load()['nonce'], 'P-OK'),
                                          'branch': 's7-%s-%d' % (self.load()['nonce'], index)})
        return self.prepared(task)

    def prepared(self, task, timeout=POLL['prepare']):
        """Fix round 1 item 6 (run 1's CL3 exit 128): agents.create replies `preparing` and the product adds the worktree
        in the background (crates/agents/src/create.rs:177; actions.rs:15 refuses an action while preparing). Poll
        agents.get until the task left `preparing` and its folder has the worktree's `.git` file, before any harness git
        call or action. Returns the fresh task; `failed` or the bound raises before anything touches the folder."""
        deadline = self.clock.monotonic() + timeout
        while True:
            current = self.rpc('agents.get', {'id': task['id']})
            state, tree = current.get('state'), current.get('worktreePath')
            if state == 'failed':
                raise RuntimeError('Owned task %s failed while preparing (%s)' % (task['id'], redact_text(str(current.get('cleanupError')), 300)))
            if state not in ('preparing', None) and tree and (Path(tree) / '.git').is_file():
                return current
            if self.clock.monotonic() >= deadline:
                raise TimeoutError('Owned task %s still %s after %d s; folder %s' % (task['id'], state, timeout,
                                                                                   'present' if tree and Path(tree).exists() else 'absent'))
            self.clock.sleep(0.5)

    def discard(self, agent_id, project_id, row=None, *, unchanged_head=None):
        """As the app's review action (useReviewAction.ts:65-75): the discard preview with the task id, then
        agents.discard_check, then agents.discard with its expect."""
        self.ensure(row, trust_context(project_id, 'discard', agent_id=agent_id))
        check = self.rpc('agents.discard_check', {'id': agent_id})
        if unchanged_head is not None and (check.get('headOid') != unchanged_head or not check.get('fingerprint')
                                           or check.get('dirtyFiles') != 1 or check.get('unmergedCommits') != 0
                                           or check.get('hasSubmodules') is not False):
            return {'check': check, 'error': 'Unexpected change before second discard confirmation'}
        expect = {'headOid': check['headOid'], 'unmergedCommits': check['unmergedCommits']}
        if check.get('fingerprint') is not None:
            expect['discardFingerprint'] = check['fingerprint']
        try:
            return {'check': check, 'task': self.rpc('agents.discard', {'id': agent_id, 'expect': expect})}
        except Exception as error:
            return {'check': check, 'error': str(error)[:500], 'code': error_code(error)}

    def branch_listed(self, project, branch):
        return bool(daemon_case_helpers.git_owned(project, 'branch', '--list', branch).stdout.strip())

    def worktree_listed(self, project, folder):
        listing = daemon_case_helpers.git_owned(project, 'worktree', 'list', '--porcelain').stdout
        return any(line == 'worktree ' + folder for line in listing.splitlines())

    def commit_project_toml(self, name, text):
        """The only project edits a case commits: P-CL's failing/fixed teardown (fixture texts). The same text again is
        not committed (git would refuse an empty commit)."""
        path = Path(self.load()['projectPaths'][name]) / '.devbox/devbox.toml'
        if path.is_file() and path.read_text() == text:
            return False
        path.write_text(text)
        daemon_case_helpers.git_owned(path.parent.parent, 'add', '.devbox/devbox.toml')
        daemon_case_helpers.git_owned(path.parent.parent, 'commit', '-qm', 's7 cl teardown')
        return True

    def commit_file(self, tree, name, case):
        """One owned commit in a task folder: a new file whose name is the row's own, so no two tasks add the same."""
        (Path(tree) / name).write_text('s7 %s\n' % case.lower())
        daemon_case_helpers.git_owned(tree, 'add', name)
        daemon_case_helpers.git_owned(tree, 'commit', '-qm', 's7 ' + case.lower())

    def squash_merge(self, task, project_id, row):
        """As CL2 and the app's merge (useReviewAction.ts:65-75): agents.review, the merge preview with the task id,
        agents.changes, then the squash merge with its expect. With cleanup_after_close (crates/daemon/src/lib.rs)
        the merge reply already carries the automatic cleanup's cleanupError."""
        self.rpc('agents.review', {'id': task['id']})
        self.ensure(row, trust_context(project_id, 'merge', agent_id=task['id']))
        changes = self.rpc('agents.changes', {'id': task['id']})
        expect = {'headOid': changes['headOid'], 'baseOid': changes['baseOid']}
        try:
            merged = self.rpc('agents.merge', {'id': task['id'], 'strategy': 'squash', 'message': None, 'expect': expect})
            return {'state': merged.get('state'), 'cleanupError': merged.get('cleanupError')}
        except Exception as error:
            return {'error': redact_text(str(error), 400), 'code': error_code(error)}

    def gone(self, project, task):
        """The task's folder is absent and its branch is no longer listed in the project."""
        branch = 'agent/' + (task.get('branch') or '').split('/')[-1]
        return {'worktreeGone': not Path(task['worktreePath']).exists(), 'branchGone': not self.branch_listed(project, branch)}

    # --- C1 (D1: the notice after `setup --json --restart`; the plain relaunch is recorded only) ---
    def c1(self):
        require_lock()
        m = self.load()
        config = Path(m['configPath'])
        original = m['configText'].encode()
        if config.read_bytes() != original:
            raise RuntimeError('Owned config.toml is not the fixture text; C1 does not start')
        backup = Path(m['fixtureRoot']) / 'config.toml.s7-backup'
        with backup.open('xb') as stream:
            stream.write(original)
        broken = original + b'\n[[\n'
        row = {'configPath': str(config), 'brokenSha256': sha256(broken), 'originalSha256': sha256(original), 'steps': []}
        restored = False

        def step(name, action):
            value = action()
            info = self.info()
            data = config.read_bytes()
            # Fix round 1 item 4: the product omits an empty list (crates/protocol/src/system.rs:29-31), so an absent
            # field is [] whenever system.info answered; no answer stays None.
            problems = None if 'error' in info else list(info.get('startupProblems') or [])
            row['steps'].append({'step': name, 'result': value, 'startupProblems': problems, 'fileSha256': sha256(data),
                                 'daemon': unit_ids(), 'infoError': info.get('error')})
            return problems, data
        try:
            config.write_bytes(broken)
            config.chmod(0o600)
            if self.win:
                step('app-relaunch', lambda: {'stop': self.win.stop_owned(), 'launch': self.win.launch()})
                # The existing daemon can answer system.info while the app still holds the setup
                # journal lock. Wait for this launch's first paint before starting the CLI setup.
                row['relaunch'] = self.win.sc2(row['steps'][0]['result']['launch'], self.clock)
            step('setup-launch', lambda: self.daemon.setup('launch'))
            problems, data = step('setup-redeploy', lambda: self.daemon.setup('redeploy'))
            named = [p for p in problems or [] if str(config) in json.dumps(p, ensure_ascii=False)]
            parts = {'a': bool(named) and row['steps'][-1]['daemon'].get('ActiveState') == 'active',
                     'b': all(s['fileSha256'] == row['brokenSha256'] for s in row['steps'])}
            config.write_bytes(original)
            config.chmod(0o600)
            restored = True
            problems, data = step('restore-redeploy', lambda: self.daemon.setup('redeploy'))
            parts['c'] = problems == [] and sha256(data) == row['originalSha256'] and row['steps'][-1]['daemon'].get('ActiveState') == 'active'
            row['parts'] = parts
            row['launchOnlyStartupProblems'] = next((s['startupProblems'] for s in row['steps'] if s['step'] == 'setup-launch'), None)
            failed = [k for k, v in parts.items() if not v]
            if failed:
                self.finish('C1', 'FAIL', row, 'Failed parts: ' + ','.join(failed))
            elif self.win:
                self.finish('C1', 'PASS', row, 'D1: notice after setup --json --restart; the app relaunch is recorded only')
            else:
                self.finish('C1', 'NOT_RUN', row, self.windows_half(), partial=sorted(parts))
        finally:
            if not restored:
                config.write_bytes(original)
                config.chmod(0o600)
                try:
                    row['emergencyRestore'] = self.daemon.setup('redeploy')
                except Exception as error:  # the original error stays the one raised
                    row['emergencyRestore'] = {'error': str(error)[:300]}
                dump(self.cases / 'C1-restore.json', row)

    # --- CS3 --------------------------------------------------------------------------------------
    def cs3(self):
        require_lock()
        def same_active_unit(a, b):
            return (not a.get('error') and not b.get('error')
                    and a.get('ActiveState') == b.get('ActiveState') == 'active'
                    and re.fullmatch(r'[1-9][0-9]*', a.get('MainPID') or '') is not None
                    and a['MainPID'] == b.get('MainPID')
                    and re.fullmatch(r'[0-9a-f]{32}', a.get('InvocationID') or '') is not None
                    and a['InvocationID'] != '0' * 32 and a['InvocationID'] == b.get('InvocationID'))

        row = {'steps': [], 'before': unit_ids()}
        before_setup = row['before']
        if self.win:
            row['relaunch'] = {'stop': self.win.stop_owned(), 'launch': self.win.launch()}
            launch = row['relaunch']['launch']
            row['nativeStartup'] = self.win.sc2(launch, self.clock)
            pid = str(launch['pid'])
            ready = any(paint['run'] == pid for paint in row['nativeStartup'].get('firstDataPainted', []))
            row['afterRelaunch'] = unit_ids()
            if not ready or not same_active_unit(row['before'], row['afterRelaunch']):
                self.finish('CS3', 'FAIL', row, 'Native relaunch did not prove completed startup with the same daemon')
                return
            # Windows and this helper capture different login environments. Establish the helper's
            # environment once before testing whether an identical setup skips the restart.
            row['setupBaseline'] = self.daemon.setup('launch')
            before_setup = unit_ids()
        report = self.daemon.setup('launch')
        after = unit_ids()
        row.update(beforeSetup=before_setup, after=after, setup=report)
        restart = next((s for s in report.get('steps') or [] if s['id'] == 'restart'), None)
        parts = {'a': same_active_unit(before_setup, after),
                 'b': bool(restart) and restart['ok'] is True and restart['message'] == SKIPPED}
        row['parts'] = parts
        if not all(parts.values()):
            self.finish('CS3', 'FAIL', row, 'Failed parts: ' + ','.join(k for k, v in parts.items() if not v))
        elif self.win:
            self.finish('CS3', 'PASS', row)
        else:
            self.finish('CS3', 'NOT_RUN', row, self.windows_half(), partial=sorted(parts))

    # --- CS4 --------------------------------------------------------------------------------------
    def cs4(self, sampled=None):
        """The startup doctor sampled at the first setup (or now), then system.doctor."""
        require_lock()
        doctor = sampled or self.daemon.startup_doctor(sampled=True)
        tools = {c['id'] for c in self.rpc('system.doctor', {}).get('checks') or []}
        descendants = doctor.get('descendants') or {}
        flagged, loops = descendants.get('flagged'), descendants.get('loops')
        row = {'startupDoctor': doctor, 'systemDoctorTools': sorted(t for t in tools if t.startswith('tool.'))}
        # M1: (a) is "no flagged descendant" (matrix CS4), proven only by at least one completed sampler pass.
        parts = {'a': flagged == [], 'b': {'tool.claude', 'tool.codex', 'tool.opencode', 'tool.pi', 'tool.agy'} <= tools}
        row['parts'] = parts
        if flagged is None:
            self.finish('CS4', 'NOT_RUN', row, 'The startup doctor was not sampled')
        elif type(loops) is not int or loops < 1:
            self.finish('CS4', 'NOT_RUN', row, 'The descendant sampler completed no pass (loops=%r)' % (loops,))
        elif all(parts.values()):
            self.finish('CS4', 'PASS', row)
        else:
            self.finish('CS4', 'FAIL', row, 'Failed parts: ' + ','.join(k for k, v in parts.items() if not v))

    # --- CS5 (Linux check; the hook half comes from U1 (b)) --------------------------------------
    def cs5(self, hook_half, upgrade_reason=None):
        require_lock()
        m = self.load()
        ids = unit_ids()
        pid = int(ids['MainPID'] or 0)
        artifact = m['linuxArtifacts']['candidate']
        link = os.readlink('/proc/%d/exe' % pid) if pid > 1 else None
        with installed_binary(Path(m['acceptBinary']), artifact['sha256'], home=self.home) as (fd, target):
            pinned = os.fstat(fd)
            running = os.stat('/proc/%d/exe' % pid) if pid > 1 else None
            same = running is not None and (pinned.st_dev, pinned.st_ino) == (running.st_dev, running.st_ino)
        expected = str(self.home / '.local/share/devbox-accept/bin' / ('devbox-' + artifact['sha256']))
        row = {'mainPid': pid, 'exe': link, 'expected': expected, 'pinnedInode': same, 'hookHalf': hook_half}
        parts = {'a': link == expected and same, 'b': hook_half}
        row['parts'] = parts
        reasons = [r for r in (upgrade_reason, None if hook_half is not None else self._reason('R-Q1')) if r]
        if parts['a'] is False or hook_half is False:
            self.finish('CS5', 'FAIL', row, 'Failed parts: ' + ','.join(k for k, v in parts.items() if v is False))
        elif reasons or not self.win:
            self.finish('CS5', 'NOT_RUN', row, ' '.join(reasons + ([] if self.win else [self.windows_half('CS5.windows')])),
                        partial=[k for k, v in parts.items() if v])
        else:
            self.finish('CS5', 'PASS', row)

    def _reason(self, code):
        import evidence
        return evidence.reason(code)

    # --- SV1 --------------------------------------------------------------------------------------
    def owned_run(self, project_id, def_id, start, timeout=POLL['start']):
        """Discover the started run through runtime.runs (recorded on disk by the RPC recorder)."""
        deadline = self.clock.monotonic() + timeout
        while True:
            items = self.rpc('runtime.runs', {'projectId': project_id, 'limit': 10}).get('items') or []
            mine = [r for r in items if r.get('defId') == def_id and r.get('projectId') == project_id]
            if mine:
                return mine[0]
            if start.done.is_set() and isinstance(start.result, dict) and start.result.get('defId') == def_id:
                return start.result
            if start.done.is_set() and start.error:
                raise RuntimeError('runtime.start failed: ' + start.error)
            if self.clock.monotonic() >= deadline:
                raise TimeoutError('Owned run %s not visible within %d s' % (def_id, timeout))
            self.clock.sleep(0.5)

    def sv1(self):
        require_lock()
        project_id = self.project('P-SV')
        row = {'trust': []}
        # Fix round 1 item 5: the app's run path (useRunActions.tsx:30-39): start; on a project trust error the run
        # preview {run, nulls}, the approval, then one retry. The refused start creates nothing (runtime/src/graph.rs:79-86).
        start = Background(lambda: with_trust(self.rpc, trust_context(project_id, 'run'),
                                              lambda: self.rpc('runtime.start', {'projectId': project_id, 'id': 's7sv1'}), row['trust']))
        run = self.owned_run(project_id, 's7sv1', start)
        run_id = run['id']
        row['runId'] = run_id
        states = []
        deadline = self.clock.monotonic() + 30
        while self.clock.monotonic() < deadline:
            detail = self.rpc('runtime.get', {'runId': run_id})['run']
            states.append(detail.get('state'))
            if detail.get('state') == 'running' or detail.get('state') not in LIVE:
                break
            self.clock.sleep(0.5)
        hits, started = [], self.clock.monotonic()
        while self.clock.monotonic() - started <= POLL['logs']:
            found = self.rpc('logs.search', {'sources': [{'kind': 'run', 'runId': run_id}], 'query': 's7-sv1-up', 'regex': False, 'limit': 10})
            hits = found.get('items') or found.get('hits') or []
            if hits:
                break
            self.clock.sleep(1)
        row['logHits'] = len(hits)
        row['logSeconds'] = round(self.clock.monotonic() - started, 3)
        row['stop'] = self.rpc('runtime.stop', {'runId': run_id})
        final = self.rpc('runtime.get', {'runId': run_id})['run']
        unit = run_unit_state(run_id)
        row.update(states=states, final=final.get('state'), unit=unit, startReturned=start.done.is_set())
        parts = {'running': 'running' in states, 'logs': bool(hits), 'stopped': final.get('state') == 'stopped' and unit.get('ActiveState') in ('inactive', None)}
        row['parts'] = parts
        self.finish('SV1', 'PASS' if all(parts.values()) else 'FAIL', row, None if all(parts.values()) else 'Failed parts: ' + ','.join(k for k, v in parts.items() if not v))

    # --- NT1 --------------------------------------------------------------------------------------
    def nt1(self, run=subprocess.run):
        require_lock()
        m = self.load()
        text = 's7-nt1-' + m['nonce']
        vault = Path(m['vaultPath'])
        artifact = m['linuxArtifacts'][m['phase']]
        env = {'HOME': str(self.home), 'PATH': '/usr/bin:/bin', 'XDG_RUNTIME_DIR': f'/run/user/{os.getuid()}'}
        with installed_binary(Path(m['acceptBinary']), artifact['sha256'], home=self.home) as (fd, target):
            result = run([target, '--instance', 'accept', 'note', 'add', text], executable='/proc/self/fd/%d' % fd, pass_fds=(fd,),
                         capture_output=True, text=True, timeout=15, env=env)
        printed = result.stdout.strip().splitlines()[-1] if result.stdout.strip() else ''
        path = Path(printed) if printed.startswith('/') else vault / printed
        inside = bool(printed) and '..' not in Path(printed).parts and path.resolve().is_relative_to(vault.resolve())
        holds = inside and path.is_file() and not path.is_symlink() and text in path.read_text(errors='replace')
        found, started = False, self.clock.monotonic()
        while self.clock.monotonic() - started <= POLL['notes']:
            items = self.rpc('search.notes', {'text': text, 'limit': 5}).get('items') or []
            if any(str(i.get('path')) in (printed, str(path)) or (str(path).endswith('/' + str(i.get('path')))) for i in items):
                found = True
                break
            self.clock.sleep(1)
        row = {'exit': result.returncode, 'printed': printed, 'insideVault': inside, 'holdsText': holds, 'searchFound': found,
               'searchSeconds': round(self.clock.monotonic() - started, 3), 'stderr': redact_text(result.stderr) if result.returncode else None}
        ok = result.returncode == 0 and inside and holds and found
        self.finish('NT1', 'PASS' if ok else 'FAIL', row, None if ok else 'note add / search.notes criteria not met')

    # --- CL1 --------------------------------------------------------------------------------------
    def _ui(self, key):
        import evidence
        return evidence.ui(evidence.ROW_TEXT[key])

    # --- CS10 (Windows flow only) -----------------------------------------------------------------
    def cs10(self):
        require_lock()
        settings = self.win.settings_drvfs()
        stage = self.win.stage_drvfs()
        original = settings.read_bytes()
        backup = stage / 'settings.json.s7-backup'
        with backup.open('xb') as stream:
            stream.write(original)
        row = {'settings': str(settings), 'stop': self.win.stop_owned()}
        restored = False
        try:
            settings.write_bytes(b'{')
            before = sorted(p.name for p in settings.parent.iterdir())
            row['launch'] = self.win.launch()
            self.clock.sleep(30)
            row['stopAfter'] = self.win.stop_owned()
            after = sorted(p.name for p in settings.parent.iterdir())
            row.update(brokenSha256=sha256(b'{'), afterSha256=sha256(settings.read_bytes()), namesBefore=before, namesAfter=after)
            ok = row['afterSha256'] == row['brokenSha256'] and before == after
            settings.write_bytes(original)
            restored = True
            row['restoredSha256'] = sha256(settings.read_bytes())
            if not ok:
                self.finish('CS10', 'FAIL', row, 'The broken settings.json changed or a file appeared beside it')
            else:
                self.finish('CS10', 'NOT_RUN', row, self._ui('CS10.ui'), partial=['file'])
        finally:
            if not restored:
                settings.write_bytes(original)

    # --- N1-ACCEPT (Windows flow only) ------------------------------------------------------------
    def n1_accept(self, candidate_sha, show):
        require_lock()
        root = self.win.install_drvfs()
        row = {}
        ok = True
        for name in ('LICENSE', 'THIRD_PARTY_NOTICES.md'):
            path = root / name
            regular = path.is_file() and not path.is_symlink()
            data = path.read_bytes() if regular else b''
            expected = sha256(show(candidate_sha + ':' + name))
            row[name] = {'regular': regular, 'sha256': sha256(data) if regular else None, 'expected': expected}
            ok = ok and regular and sha256(data) == expected
            if name == 'THIRD_PARTY_NOTICES.md':
                flat = ' '.join(data.decode('utf-8', 'replace').split())
                row[name]['lines'] = {line: line in flat for line in NOTICE_LINES}
                ok = ok and all(row[name]['lines'].values())
        self.finish('N1-ACCEPT', 'PASS' if ok else 'FAIL', row, None if ok else 'Installed notices differ from the candidate')
