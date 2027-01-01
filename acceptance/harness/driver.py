#!/usr/bin/env python3
"""S7-14 accept-channel acceptance entry point (one windows-acceptance lock, stage to cleanup).

Flows (changes §1.1, §6, §7, §8.0):
- `wsl-fresh`, `wsl-upgrade`: the owned accept daemon from the pinned Linux artifact, with the product's
  own install/exec scripts and setup/doctor argv. These paths never start a Windows program and never
  call native() or the interop probe.
- `fresh`, `upgrade`: the accept NSIS installer(s) on Windows; they need Q0 and a passing interop probe.
- `update` (1.0.1): the baseline accept install updates itself to the candidate installer with the app's own
  update commands (update_flow.py); the same needs as the other Windows flows.

Never downloads, dispatches or selects a workflow run. Fails closed before the lock unless the
two-part approval binds every helper byte (helperSha256) and this run's inputs (binding: source
binding, flow, cases, answers, SHAs, runs, branches, artifact folders and digests, windowsLocal).
"""
from pathlib import Path
import sys

# M13: no bytecode beside the helpers (S6 C3). This process writes none, every child Python gets -B, and a
# __pycache__ already in $H refuses the run before any helper module could be loaded from it.
sys.dont_write_bytecode = True


def refuse_bytecode(base):
    cache = Path(base) / '__pycache__'
    if cache.exists() or cache.is_symlink():
        raise SystemExit('Refusing to start: %s exists; remove it (the helpers run with python3 -B)' % cache)


if __name__ == '__main__':
    refuse_bytecode(Path(__file__).resolve().parent)

import agents_live
import daemon_rows
import evidence as ev
import json
import mcp_stdio
import os
import subprocess
import sys
import time
import uuid
import view_fixture
import wsl_daemon
from common import (
    BASE, cgroup_evidence, dump, error_evidence, evidence_root, redact_text, require_lock,
    update_manifest, BRIDGE_LOG_ENV, BRIDGE_REPEATS, collect_bridge_repeats,
)
from coordinator import Coordinator
from driver_cleanup import SessionCleanup, a7_decision, quit_after_update
from driver_support import (
    CLAUDE, CODEX, DaemonOps, GH, NativeOps, OPENCODE, PENDING, PI, WSL_DIFFERENCES, a6_decision,
    classify, command, gates, m4_decision, merge_manifest, parse, probe_marker, selected_cases, sides_of,
    timed_out, tmux_decision, wsl_owned,
)
from driver_windows import WindowsFlows
from evidence import (
    FLOWS, REPO, UPGRADE_FLOWS, Unavailable, WINDOWS_FLOWS, WSL_FLOWS, artifact_digest, initial, record,
    verify_artifact_dir, verify_run,
)
from fixture import BINDING_FILE, delegate_windows, inspect_accept_absent, stage, verify_source


class Session(WindowsFlows, SessionCleanup):
    def __init__(self, args, ctx, owner, root):
        self.args, self.ctx, self.root = args, ctx, Path(root)
        self.worktree_stat = os.stat(args.worktree)
        self.start_tick = time.clock_gettime_ns(time.CLOCK_BOOTTIME) * os.sysconf('SC_CLK_TCK') // 1_000_000_000
        self.flow_name, self.cases = args.flow, args.cases
        self.answers, self.binding, self.sides = ctx['answers'], ctx['binding'], ctx['sides']
        runs = self.root / 'runs'
        if runs.is_symlink():
            raise ValueError('runs must not be a symlink')
        runs.mkdir(mode=0o700, exist_ok=True)
        self.token = (args.candidate_sha[:8] + '-' + uuid.uuid4().hex[:8]).lower()
        self.evidence = runs / self.token
        self.evidence.mkdir(mode=0o700)
        (self.evidence / 'cases').mkdir(mode=0o700)
        os.environ[BRIDGE_LOG_ENV] = str(self.evidence / 'bridge-repeats.jsonl')  # inherited by the child helpers
        self.outcome = {'flow': args.flow, 'candidate': {k: v for k, v in self.sides['candidate'].items()}, 'baseline': self.sides.get('baseline'),
                        'selectedCases': self.cases, 'status': 'RUNNING', 'evidenceDirectory': str(self.evidence), 'started': time.time(),
                        'lockOwnerPid': owner, 'cgroup': cgroup_evidence(), 'answers': self.answers, 'windowsLocal': args.windows_local,
                        'phases': [], 'cleanup': [], 'bridgeRepeats': BRIDGE_REPEATS}
        self.matrix = initial(self.binding, args.flow, self.cases, self.answers)
        for case in FLOWS[args.flow]:
            if case not in self.cases:
                self.matrix['cases'][case]['reason'] = 'Not selected for this run'
        self.coordinator = Coordinator(self.outcome, self.save)
        self.ownership = None
        self.before = {'wsl': None, 'windows': None}
        self.scripts, self.chains, self.mcp_clients, self.closed_mcp = {}, {}, [], []
        self.counter = iter(range(1, 900)).__next__
        self.stage_dir = None
        self.installed = self.launched = False
        self.legacy_prefixes = []
        self.local = None
        self.phase_started = time.time()
        # 1.0.1 (D5): set once the update flow recorded update-begin; A7's planted set or its plant error.
        self.update_begun, self.a7 = False, None

    # --- evidence ----------------------------------------------------------------------------------
    def save(self):
        problem = collect_bridge_repeats()
        if problem:
            self.outcome['bridgeLogError'] = problem
        dump(self.evidence / 'driver-result.json', self.outcome)
        dump(self.evidence / 'acceptance.json', self.matrix)

    def observed(self, name, operation, needs=()):
        def act():
            self.phase_started = time.time()
            value = operation()
            dump(self.evidence / (name + '.json'), value)
            return value
        return self.coordinator.phase(name, act, needs)

    def case_result(self, case, status, files, reason=None, partial=None, failure=None, **details):
        if self.flow_name in WSL_FLOWS:
            details.setdefault('wslDifferences', 'driver-result.json#wslDifferences')
        try:
            record(self.matrix, case, status, files, reason, failure=failure, partial=partial, **details)
        except ValueError as error:
            # Only a PASS can be refused: the evidence does not support it, which is not a product failure.
            record(self.matrix, case, 'NOT_RUN', files, 'Evidence gate refused the %s (harness): %s' % (status, error))
        self.save()

    def pending(self, case):
        return case in self.cases and self.matrix['cases'][case]['status'] == 'NOT_RUN' and self.matrix['cases'][case]['reason'] == PENDING

    def journal_since(self, t0):
        """Owned daemon journal lines since t0, for the attribution counts only (never stored). Item 6: a failed read keeps
        its exit code and redacted stderr in the outcome (`journalErrors`, at most 20), since no lines means no attribution."""
        try:
            result = subprocess.run(['journalctl', '--user', '-u', 'devbox-accept@accept.service', '--since', '@%d' % int(t0), '-o', 'cat', '--no-pager',
                                     '-n', '2000'], capture_output=True, text=True, timeout=20,
                                    env={'XDG_RUNTIME_DIR': f'/run/user/{os.getuid()}', 'PATH': '/usr/bin:/bin'})
        except Exception as error:
            self.journal_failed(error_evidence(error))
            return []
        if result.returncode:
            self.journal_failed({'exit': result.returncode, 'stderr': redact_text(result.stderr, 400)})
        return result.stdout.splitlines()

    def journal_failed(self, row):
        errors = self.outcome.setdefault('journalErrors', [])
        if len(errors) < 20:
            errors.append(row)

    def guarded(self, cases, function):
        """Run one case or one group; an error ends only the cases still pending (classify()).

        The first pending case takes the error's status; the others are NOT_RUN "not reached" unless the
        error itself is a NOT_RUN kind (then they share its reason). A recorded FAIL is never overwritten.
        """
        selected = [c for c in cases if c in self.cases]
        if not selected:
            return
        t0 = time.time()
        try:
            function(set(selected))
        except Exception as error:
            pending = [case for case in selected if self.pending(case)]
            if not pending:
                return
            status, reason, failure = classify(error, lambda: self.journal_since(t0))
            files = []
            if isinstance(error, wsl_daemon.StepFailed):
                name = 'cases/' + pending[0] + '-step.json'
                dump(self.evidence / name, error.row)
                files.append(name)
            elif isinstance(error, agents_live.StopPrompt):
                # Fix round 1 item 7 and round 2 item 1: the pattern, the matched lines with context, the last 15 lines.
                name = 'cases/' + pending[0] + '-stop.json'
                dump(self.evidence / name, agents_live.stop_evidence(error))
                files.append(name)
            elif status == 'FAIL':
                # Fix round 1 item 6: the error's bounded, redacted stderr (CommandFailed) or message, never raw text.
                name = 'cases/' + pending[0] + '-error.json'
                dump(self.evidence / name, error_evidence(error))
                files.append(name)
            first = True
            for case in pending:
                if first or status == 'NOT_RUN':
                    self.case_result(case, status, files, reason, failure=failure)
                else:
                    self.case_result(case, 'NOT_RUN', [], 'Not reached: an earlier case of this group ended (%s)' % reason[:200])
                first = False

    def run_case(self, case, function):
        self.guarded([case], lambda _selected: function())

    # --- owned instance ----------------------------------------------------------------------------
    def rpc(self, method, params=None):
        return wsl_owned.rpc_owned(self.ownership, method, params or {})

    def load(self):
        if hasattr(self, 'mcp_stage'):
            return getattr(self, 'mcp_owner', self.mcp_stage).read(self.ownership)
        return json.loads(Path(self.ownership).read_text())

    def set_phase(self, side):
        row = self.sides[side]
        change = lambda m: m.update(phase=side, phaseSha=row['sha'], phaseVersion=row['version'])
        if hasattr(self, 'mcp_stage'):
            self.mcp_stage.update(self.ownership, change)
        else:
            update_manifest(self.ownership, change)

    def remote_run(self, side):
        row = self.sides[side]
        try:
            run = json.loads(command([GH, 'api', f'repos/{REPO}/actions/runs/{row["runId"]}'], timeout=60).stdout)
        except Exception as error:
            raise Unavailable('Read-only GitHub run metadata unavailable; provenance unproven: ' + str(error)[:300])
        verify_run(run, row['sha'], row['runId'], row['branch'])
        return {k: run.get(k) for k in ('id', 'head_sha', 'head_branch', 'path', 'event', 'status', 'conclusion', 'html_url', 'created_at', 'updated_at')}

    def installer_gate(self):
        files = []
        for side, row in self.sides.items():
            chain = self.observed('artifact-chain-' + side, lambda row=row: verify_artifact_dir(row['dir'], row['sha'], row['runId'], row['version']))
            if artifact_digest(row['dir']) != row['artifactSha256']:
                raise ValueError('Artifact bytes changed after the approval gate: ' + side)
            chain['linux'] = dict(chain['linux'], path=str(Path(row['dir']) / 'devbox-linux' / 'devbox-linux'))
            self.chains[side] = chain
            self.observed('verified-workflow-' + side, lambda side=side: self.remote_run(side))
            files += ['artifact-chain-' + side + '.json', 'verified-workflow-' + side + '.json']
        self.matrix['gates']['installer'] = {'status': 'PASS', 'evidence': files}
        self.save()

    def stage_fixture(self, mode, proof):
        extra = {'flow': self.flow_name, 'answers': self.answers, 'baselineSha': (self.sides.get('baseline') or {}).get('sha'),
                 'linuxArtifacts': {side: chain['linux'] for side, chain in self.chains.items()}, 'phase': None, 'phaseSha': None, 'phaseVersion': None}
        if self.flow_name == 'fresh' and tuple(self.cases) == ev.DRAFT_CASES:
            extra['draftProbe'] = True
        source = {}
        if 'MCPAPP' in self.cases:
            if mode != 'windows' or not ev.mcp_app_run(self.flow_name, self.cases, self.answers):
                raise Unavailable('The MCP Apps fixture requires the approved dedicated Windows run')

            # Even if exclusive creation fails, teardown must never adopt an existing file by name.
            self.mcp_stage = None

            def remember(path, manifest):
                # Start with the exclusive claim, then pin each write even if staging is interrupted.
                self.ownership = path
                self.mcp_stage = view_fixture.McpStage(self.evidence, manifest)
                return lambda: self.mcp_stage.update(path, lambda row: row.update(manifest))

            extra['mcpApps'] = True
            extra['mcpCases'] = list(self.cases)
            source.update(worktree=self.args.worktree, mcp_record=remember)
        for case in ev.PF_CASES:
            if case in self.cases:
                extra['pfCase'] = case
        self.ownership = Path(self.coordinator.phase('stage-fixture', lambda: stage(self.args.candidate_sha, self.evidence, mode, proof, root=self.root,
                                                                                    upgrade=self.flow_name in UPGRADE_FLOWS, extra=extra, **source)))
        self.outcome['ownership'] = str(self.ownership)
        for side, row in self.sides.items():
            self.scripts[side] = wsl_daemon.scripts(self.args.worktree, row['sha'], self.binding[side]['files'][wsl_daemon.DEPLOY_CORE])
        dump(self.evidence / 'product-scripts.json', {side: value['sha256'] for side, value in self.scripts.items()})

    def instance(self, side, timeout=120):
        deadline = time.monotonic() + timeout
        while True:
            try:
                proof = wsl_owned.instance_proof(self.load())
                break
            except Exception as error:
                if hasattr(self, 'mcp_stage') and self.mcp_stage.lost:
                    raise
                if time.monotonic() >= deadline:
                    raise RuntimeError('Owned accept instance not proven within %d s: %s' % (timeout, str(error)[:400]))
                time.sleep(2)
        dump(self.evidence / ('instance-proof-' + side + '.json'), proof)
        return proof

    def mcp(self, baseline=False):
        def record_process(row):
            update_manifest(self.ownership, lambda m: m.setdefault('mcpProcesses', []).append(row))
        sha = self.chains['baseline']['linux']['sha256'] if baseline else None
        client = mcp_stdio.McpClient(self.load, wsl_daemon.HOME, record_process, baseline_sha256=sha)
        self.mcp_clients.append(client)
        return client.start()

    def close_mcp(self):
        rows = []
        for client in self.mcp_clients:
            try:
                rows.append(client.close())
            except Exception as error:
                rows.append({'error': str(error)[:300]})
        dump(self.evidence / 'mcp-closed.json', {'blocks': self.closed_mcp, 'atEnd': rows})

    def live(self):
        m = self.load()
        native_flow = self.flow_name in WINDOWS_FLOWS
        pane = agents_live.Pane(self.load, self.answers, m['nonce'])
        return agents_live.Live(self.rpc, self.load, self.case_result, self.evidence, self.answers, m['nonce'], pane, None, counter=self.counter,
                                surface='installed-native' if native_flow else 'wsl-artifact', windows_half=None if native_flow else ev.reason('R-IOP½'))

    def with_mcp(self, function, baseline=False):
        """One owned MCP process per tool block (changes §8.1.3): SIGTERM, then SIGKILL, when the block ends.

        M10: a server that does not start ends the block's rows NOT_RUN with that reason (Unavailable), not FAIL."""
        try:
            client = self.mcp(baseline=baseline)
        except Exception as error:
            self.closed_mcp.append({'startError': error_evidence(error)})
            raise Unavailable('The owned MCP server did not start (%s); the block was not run' % redact_text(str(error), 300)) from None
        try:
            return function(client)
        finally:
            self.closed_mcp.append(client.close())

    def validate(self, parse):
        argv = ['python3', '-B', BASE / 'validate.py', '--worktree', self.args.worktree, '--source-sha', self.args.candidate_sha]
        if parse:
            argv.append('--powershell-parse')
        return json.loads(command(argv, timeout=240).stdout)

    # --- WSL-only flows (changes §7): no native(), no interop probe ------------------------------------
    def wsl_start(self, side, sampled=False):
        """The product's install script, then its Launch setup and startup doctor, for one phase."""
        self.observed('install-' + side, lambda: wsl_daemon.install_binary(self.load(), side, self.scripts[side]))
        self.set_phase(side)
        t0 = time.time()
        self.observed('setup-' + side, lambda: wsl_daemon.setup(self.load(), side, 'launch', self.scripts[side], journal=lambda: self.journal_since(t0)))
        sampler = wsl_daemon.Sampler() if sampled else None
        return self.observed('startup-doctor-' + side, lambda: wsl_daemon.startup_doctor(self.load(), side, self.scripts[side], sampler=sampler,
                                                                                         journal=lambda: self.journal_since(t0)))

    def wsl_flow(self):
        self.outcome['wslDifferences'] = WSL_DIFFERENCES
        self.outcome['powershellParse'] = 'NOT_RUN: WSL-only flow; the .ps1 files are not executed (changes §13)'
        self.outcome['windowsProd'] = 'NOT_RUN: ' + ev.reason('R-IOP')
        self.observed('validate', lambda: self.validate(parse=False))
        self.installer_gate()
        self.before['wsl'] = self.observed('prod-wsl-before', wsl_owned.fingerprint)
        self.observed('wsl-preflight', inspect_accept_absent)
        drvfs = self.observed('drvfs-preflight', lambda: wsl_daemon.drvfs_absent(self.args.windows_local))
        self.stage_fixture('wsl', drvfs)
        if self.flow_name == 'wsl-fresh':
            doctor = self.wsl_start('candidate', sampled=True)
            self.observed('seal-owned-resources', lambda: wsl_owned.seal(self.ownership, self.load()))
            self.instance('candidate')
            self.identity_gates('wsl_identity')
            self.wave_w(doctor)
        else:
            self.wsl_start('baseline')
            self.observed('seal-owned-resources', lambda: wsl_owned.seal(self.ownership, self.load()))
            self.instance('baseline')
            live = self.live()
            # The rc.1 MCP process starts after the tasks and stays open across the upgrade (closed in close_mcp).
            state = agents_live.u1_prepare(live, {}, lambda: self.mcp(baseline=True))
            self.wsl_start('candidate')
            self.observed('reseal-owned-resources', lambda: wsl_owned.reseal(self.ownership, self.load()))
            self.instance('candidate')
            self.identity_gates('wsl_identity', 'upgrade_identity')
            self.upgrade_rows(live, state, win=None)

    def identity_gates(self, *names):
        for name in names:
            self.matrix['gates'][name] = {'status': 'PASS', 'evidence': ['instance-proof-candidate.json']}
        # The answers are bound by the approval's binding part (answersSha256).
        self.matrix['gates']['trust_answer'] = {'status': 'PASS', 'evidence': ['review-approval-used.json']}
        self.save()

    def wave_w(self, doctor):
        """Matrix Wave W, steps 2-12 (changes §8.0 wsl-fresh). C1 runs last before cleanup; K1X-TMUXUP after it."""
        live = self.live()
        rows = daemon_rows.DaemonRows(self.rpc, self.load, self.case_result, self.evidence, self.flow_name, daemon=DaemonOps(self), pane=live.pane,
                                      counter=self.counter, worktree=self.args.worktree)
        self.run_case('CS4', lambda: rows.cs4(sampled=doctor))
        self.run_case('CS3', rows.cs3)
        self.run_case('SV1', rows.sv1)
        self.run_case('NT1', rows.nt1)
        for cases, block in ((OPENCODE, agents_live.opencode_block), (PI, agents_live.pi_block), (CLAUDE, agents_live.claude_block),
                             (CODEX, agents_live.codex_block)):
            chosen = {c for c in cases if c in self.cases}
            if not chosen:
                continue
            # SN2 is concluded once by record_sn2(); an error that escapes a block ends only its own pending rows.
            rows_of_block = [c for c in cases if c in chosen and c != 'SN2'] or ['SN2']
            self.guarded(rows_of_block, lambda _selected, block=block, chosen=chosen: self.with_mcp(lambda client: block(live, chosen, client)))
        if 'SN2' in self.cases:
            agents_live.record_sn2(live)
        for case, function in (('CL1', rows.cl1), ('CL2', rows.cl2), ('CL3', rows.cl3), ('C1', rows.c1)):
            self.run_case(case, function)
        self.run_case('K1X-TMUXUP', lambda: self.tmux_upgrade(live))

    def tmux_upgrade(self, live):
        """K1 추가(tmux 업그레이드), Linux half, only with Q3: the user changed the host tmux; the owned unit restarts."""
        key_half = ev.ROW_TEXT['K1X-TMUXUP.key']
        if self.answers.get('Q3') is not True:
            self.case_result('K1X-TMUXUP', 'NOT_RUN', [], ev.ROW_TEXT['K1X-TMUXUP.default'] + ' ' + key_half)
            return
        read = lambda: {'version': live.pane.display('#{version}'), 'extendedKeys': live.pane.show_extended_keys()}
        before = read()
        restart = wsl_owned.restart_tmux(self.load(), 'K1X-TMUXUP')
        after, deadline = {}, time.monotonic() + 30
        while time.monotonic() < deadline:
            try:
                after = read()
            except RuntimeError:  # the restarted server may not answer yet
                after = {}
            if tmux_decision(before, after)[0] == 'PASS':
                break
            time.sleep(1)
        status, reason = tmux_decision(before, after)
        dump(self.evidence / 'cases' / 'K1X-TMUXUP.json', {'before': before, 'restart': restart, 'after': after, 'linuxHalf': status})
        files = ['cases/K1X-TMUXUP.json']
        if status == 'PASS':
            self.case_result('K1X-TMUXUP', 'NOT_RUN', files, key_half, partial=['linux'])
        else:
            self.case_result('K1X-TMUXUP', status, files, reason + ' ' + key_half)

    def upgrade_rows(self, live, state, win):
        """U1 (a)-(d), U1 추가 and CS5 once the candidate phase has started (win: NativeOps or None)."""
        cs5 = {'CS5'} if 'CS5' in self.cases else set()
        self.guarded(('U1', 'U1X'), lambda selected: self.with_mcp(lambda client: agents_live.u1_rows(live, state, selected | cs5, client)))
        if cs5 and not ({'U1', 'U1X'} & set(self.cases)):
            # CS5 alone: its hook half (U1 (b)) was not run in this selection.
            state.setdefault('cs5HookHalf', None)
        rows = daemon_rows.DaemonRows(self.rpc, self.load, self.case_result, self.evidence, self.flow_name, daemon=DaemonOps(self), win=win,
                                      counter=self.counter)
        self.run_case('CS5', lambda: rows.cs5(state.get('cs5HookHalf')))
        for task in state.get('tasks', []):
            live.end('upgrade-cleanup', task)

    # --- Windows flows (changes §5, §6): Q0 and a passing interop probe first ----------------------------
    def run(self):
        delegation_fd, _ = delegate_windows(self.evidence, self.args.candidate_sha, self.root)
        try:
            dump(self.evidence / 'review-approval-used.json', self.ctx['review'])
            if self.flow_name in WSL_FLOWS:
                self.wsl_flow()
            else:
                self.windows_flow()
            self.outcome['status'] = 'EXECUTED'
        except Unavailable as error:
            self.outcome['status'] = 'NOT_RUN'
            self.outcome['reason'] = str(error)
            for case in self.cases:
                if self.pending(case):
                    self.matrix['cases'][case]['reason'] = str(error)[:1000]
        except Exception as error:
            failure = getattr(error, 'failure', None) or ev.failure(self.outcome['phases'][-1]['name'] if self.outcome['phases'] else 'driver', error,
                                                                    stderr=getattr(error, 'stderr', None), journal=self.journal_since(self.phase_started),
                                                                    timeout=timed_out(error))
            attributed = ev.attribute(self.matrix, None, failure)
            self.outcome['reason'] = str(error)[:2000]
            self.outcome['errorType'] = type(error).__name__
            if attributed:
                # Changes §1.6: an environment stall under the recorded broken interop is NOT_RUN, never FAIL.
                self.outcome['status'] = 'NOT_RUN'
                self.outcome['originalFailure'] = attributed
                for case in self.cases:
                    if self.pending(case):
                        self.matrix['cases'][case].update(reason=ev.reason('R-IOP-STALL'), originalFailure=attributed)
            else:
                self.outcome['status'] = 'FAIL'
                for case in self.cases:
                    if self.pending(case):
                        self.matrix['cases'][case]['reason'] = 'Not reached: an earlier phase failed (%s)' % (self.outcome['phases'][-1]['name']
                                                                                                          if self.outcome['phases'] else 'driver')
        finally:
            try:
                self.close_mcp()
            except Exception as error:
                self.outcome['mcpCloseError'] = str(error)[:300]
            self.teardown()
            self.outcome['cases'] = self.matrix['cases']
            if any(row['status'] == 'FAIL' for row in self.matrix['cases'].values()):
                self.outcome['status'] = 'FAIL'
            self.save()
            os.close(delegation_fd)
        print(json.dumps({'status': self.outcome['status'], 'evidenceDirectory': str(self.evidence), 'cases': self.matrix['cases'],
                          'prodComparison': self.outcome.get('prodComparison'), 'retainedResources': self.outcome.get('retainedResources')},
                         indent=2, ensure_ascii=False))
        return 1 if self.outcome['status'] == 'FAIL' else 0

def main(argv=None):
    args = parse(argv)
    ctx = gates(args)  # fails closed before any host action
    verify_source(args.worktree, args.candidate_sha, args.baseline_sha)  # read-only git show; re-checked under the lock
    os.chdir(args.worktree)
    owner = require_lock()
    head = command(['git', 'rev-parse', 'HEAD']).stdout.strip()
    dirty = command(['git', 'status', '--porcelain']).stdout.strip()
    # S8-5 (Ruling 146): the candidate is main, which the original checkout holds, so the check worktree is
    # detached at the candidate SHA. The run's own branch is still checked (verify_run: head_branch == 'main').
    if head != args.candidate_sha or dirty:
        raise ValueError('Clean exact reviewed SHA required')
    verify_source(args.worktree, args.candidate_sha, args.baseline_sha)
    if gates(args)['approval'] != ctx['approval']:
        raise ValueError('Run inputs changed between the gates and the lock')
    root = evidence_root(args.evidence_root, create=True)
    return Session(args, ctx, owner, root).run()


if __name__ == '__main__':
    sys.exit(main())
