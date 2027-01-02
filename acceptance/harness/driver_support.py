"""Bound run inputs, provenance checks and adapters for acceptance sessions."""
import agents_live
import argparse
import importlib.util
import evidence as ev
import json
import os
import re
import subprocess
import time
import wsl_daemon
from common import BASE, evidence_root, redact_text, run_checked, update_manifest
from evidence import (
    BRANCHES, FLOWS, NEEDS, UPGRADE_FLOWS, Unavailable, WINDOWS_FLOWS, WSL_FLOWS, approval_binding,
    artifact_digest, parse_answers, verify_review, wait_sc2,
)
from fixture import BINDING_FILE
from pathlib import Path


# Read-only GitHub metadata only (`gh api repos/<repo>/actions/runs/<id>`). Absolute path: the supervisor
# environment may not include /snap/bin.
GH = '/snap/bin/gh' if Path('/snap/bin/gh').exists() else 'gh'
SHA = re.compile('[0-9a-f]{40}')
DISTRO = re.compile('[A-Za-z0-9_.-]+')
# Recorded once per WSL-only run; every WSL case points to it (changes §7 "Differences from the app path").
WSL_DIFFERENCES = {
    'transport': 'no wsl.exe --exec: the product scripts run with sh -c inside WSL',
    'environment': 'setup captures bash -lc env -0 from the harness fixed env (wsl.exe would append Windows PATH entries); '
                   'only the env file PATH entry count and a /mnt/c flag are recorded',
    'noApp': ['no App-client Hello', 'no native broker', 'no toasts', 'no Windows runs',
              "the doctor's powershell.exe probe (crates/daemon/src/doctor/os.rs) is Unavailable after its 2 s deadline"],
}
# Owned in memory by A4 (a4_windows_service mutates them); everything else is adopted from disk.
DRIVER_KEYS = ('a4', 'a4ServiceId', 'windowsProcesses')
# Both writers add to these; the merge keeps the union.
UNION_KEYS = ('projectIds', 'runIds', 'runUnits')
OPENCODE = ('H3', 'H3X-REPORT', 'H3X-CONFIG', 'H3X-SHELL', 'SN1', 'SN2', 'H3X-EXIT', 'H3X-ENV', 'H3X-NEST')
PI = ('K1X-SEND', 'H4', 'SN2')  # agents_live.pi_block's order (M8)
CLAUDE = ('H1X-TRUST', 'H1', 'H1X-SHELL', 'H1X-HELP', 'P1', 'SN2')
CODEX = ('H2X-TRUST', 'H2', 'H2X-RESUME', 'H2X-RESUME1S', 'H2X-FEEDBACK', 'H2X-SCREENS', 'H2X-SHELLMARK', 'P1X', 'SN2')


def _load_wsl_owned():
    spec = importlib.util.spec_from_file_location('wsl_owned', BASE / 'wsl-owned.py')
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


wsl_owned = _load_wsl_owned()


def seal_owned(session, action):
    """Seal the verified manifest and keep even the partial unit seal a failed setup can write."""
    manifest = session.load()
    try:
        return action(session.ownership, manifest)
    finally:
        if hasattr(session, 'mcp_stage'):
            session.mcp_stage.written(session.ownership, manifest)


def command(argv, timeout=60, check=True):
    """A harness child process. With check, a failure raises common.CommandFailed (bounded, redacted stderr)."""
    argv = list(map(str, argv))
    if not check:
        return subprocess.run(argv, capture_output=True, text=True, timeout=timeout)
    return run_checked(argv, timeout=timeout, text=True)


def timed_out(error):
    return isinstance(error, (TimeoutError, subprocess.TimeoutExpired)) or bool(getattr(error, 'timed_out', False))


def selected_cases(flow, value=None):
    """A unique, flow-ordered subset of the flow's case list whose NEEDS are selected too (changes §8.0)."""
    allowed = FLOWS[flow]
    cases = [case for case in allowed if case not in ('SC10', 'DRAFT', 'MCPAPP', *ev.PF_CASES)] if not value else value.split(',')
    for case in ev.PF_CASES:
        if case in cases and (flow != 'fresh' or cases != ['A1', 'A2', case, 'A6', 'A7', 'M4']):
            raise ValueError(case + ' needs a dedicated fresh run with cleanup')
    if 'DRAFT' in cases and (flow != 'fresh' or tuple(cases) != ev.DRAFT_CASES):
        raise ValueError('DRAFT requires its own explicit fresh run with installation and cleanup')
    if 'MCPAPP' in cases and (flow != 'fresh' or tuple(cases) != ev.MCP_APP_CASES):
        raise ValueError('MCPAPP requires its own explicit fresh run with installation and cleanup')
    if 'SC10' in cases:
        import sc10
        if tuple(cases) != sc10.CASES:
            raise ValueError('SC10 requires its own explicit fresh run with installation and cleanup')
    if not cases or any(c not in allowed for c in cases) or cases != [c for c in allowed if c in cases] or len(set(cases)) != len(cases):
        raise ValueError('Explicit unique ordered case IDs from ' + ','.join(allowed))
    for case in cases:
        missing = NEEDS[flow].get(case, set()) - set(cases)
        if missing:
            raise ValueError(case + ' requires ' + ','.join(sorted(missing)))
    return cases


def parse(argv=None):
    parser = argparse.ArgumentParser(description='S7-14 accept acceptance (run only under verify-resources.py --lock windows-acceptance)')
    parser.add_argument('--flow', required=True, choices=list(FLOWS))
    parser.add_argument('--candidate-sha', required=True)
    parser.add_argument('--candidate-run', required=True, type=int)
    parser.add_argument('--baseline-sha')
    parser.add_argument('--baseline-run', type=int)
    # 1.0.1 (D1): each side's artifact folder (<evidence root>/<name>/artifacts) and dispatch branch are run arguments
    # that the approval binding pins; no helper names a candidate.
    parser.add_argument('--candidate-artifacts', required=True)
    parser.add_argument('--baseline-artifacts')
    parser.add_argument('--candidate-branch', default=BRANCHES['candidate'])
    parser.add_argument('--baseline-branch')
    # The update shape and both source versions are bound by the run approval.
    parser.add_argument('--update-shape', choices=list(ev.UPDATE_SHAPES))
    parser.add_argument('--evidence-root')
    parser.add_argument('--worktree', default=os.getcwd())
    parser.add_argument('--cases')
    parser.add_argument('--answers', default=str(BASE / 'answers.json'))
    parser.add_argument('--review', default=str(BASE / 'review-approval.json'))
    parser.add_argument('--distro', default=os.environ.get('WSL_DISTRO_NAME'))
    # The drvfs path of Windows LocalAppData (/mnt/c/Users/<user>/AppData/Local): bound by the approval, never guessed.
    parser.add_argument('--windows-local', required=True)
    args = parser.parse_args(argv)
    problems = []
    if not SHA.fullmatch(args.candidate_sha) or args.candidate_run <= 0:
        problems.append('exact 40-hex candidate SHA and a positive run')
    upgrade = args.flow in UPGRADE_FLOWS
    if upgrade != (args.baseline_sha is not None) or upgrade != (args.baseline_run is not None):
        problems.append('--baseline-sha/--baseline-run are required for the upgrade flows and refused for the others')
    elif upgrade and (not SHA.fullmatch(args.baseline_sha) or args.baseline_run <= 0 or args.baseline_sha == args.candidate_sha):
        problems.append('exact 40-hex baseline SHA (not the candidate) and a positive run')
    if upgrade != (args.baseline_artifacts is not None):
        problems.append('--baseline-artifacts is required for the two-sided flows and refused for the others')
    if not upgrade and args.baseline_branch is not None:
        problems.append('--baseline-branch is refused for a flow without a baseline')
    if args.flow == 'update' and args.baseline_branch is None:
        problems.append('--baseline-branch is required for the update flow (its baseline is not the upgrade flows\' rc.1 branch)')
    if args.flow == 'update':
        args.update_shape = args.update_shape or ev.UPDATE_SHAPES[0]
    elif args.update_shape is not None:
        problems.append('--update-shape is only for the update flow')
    if upgrade and args.baseline_branch is None:
        args.baseline_branch = BRANCHES['baseline']
    try:
        ev.artifact_dir_name(args.candidate_artifacts)
        ev.branch_name(args.candidate_branch)
        if upgrade and args.baseline_artifacts is not None:
            ev.artifact_dir_name(args.baseline_artifacts)
            ev.branch_name(args.baseline_branch)
            if args.baseline_artifacts == args.candidate_artifacts:
                raise ValueError('The baseline and the candidate need different artifact folders')
    except ValueError as error:
        problems.append(str(error))
    if args.flow in WINDOWS_FLOWS and (not args.distro or not DISTRO.fullmatch(args.distro)):
        problems.append('--distro is required for the Windows flows')
    if not wsl_daemon.WINDOWS_LOCAL.fullmatch(args.windows_local):
        problems.append('--windows-local must be /mnt/c/Users/<user>/AppData/Local')
    try:
        args.cases = selected_cases(args.flow, args.cases)
    except ValueError as error:
        problems.append(str(error))
    if problems:
        parser.error('; '.join(problems))
    args.answers = str(Path(args.answers).resolve())
    args.review = str(Path(args.review).resolve())
    if args.flow in WSL_FLOWS:
        args.distro = None  # WSL-only flows start no Windows program
    return args


def sides_of(args):
    sides = {'candidate': {'sha': args.candidate_sha, 'runId': args.candidate_run, 'branch': args.candidate_branch,
                           'artifacts': args.candidate_artifacts}}
    if args.flow in UPGRADE_FLOWS:
        sides['baseline'] = {'sha': args.baseline_sha, 'runId': args.baseline_run, 'branch': args.baseline_branch,
                             'artifacts': args.baseline_artifacts}
    return sides


def gates(args, root=None):
    """Everything checked before the lock (changes §1.1): pure file reads, no subprocess, no host action."""
    root = root or evidence_root(args.evidence_root, create=False)
    if BINDING_FILE.is_symlink() or not BINDING_FILE.is_file():
        raise ValueError('source-binding.json is UNBOUND; the controller binds the exact candidate with bind_source.py')
    binding_bytes = BINDING_FILE.read_bytes()
    binding = json.loads(binding_bytes)
    sides = sides_of(args)
    if (binding.get('schema') != 2 or (binding.get('candidate') or {}).get('sha') != args.candidate_sha
            or (binding.get('baseline') or {}).get('sha') != (sides.get('baseline') or {}).get('sha')):
        raise ValueError('Source binding differs from this flow (candidate/baseline SHA)')
    answers_bytes = Path(args.answers).read_bytes()
    answers = parse_answers(answers_bytes)
    for side, row in sides.items():
        row['version'] = binding[side]['version']
        row['dir'] = str(ev.artifact_dir(root, row['artifacts']))  # D1: the bound folder name, checked under the evidence root
        row['artifactSha256'] = artifact_digest(row['dir'])
    shape = None
    if args.flow == 'update':
        import update_fixture  # pure; the version pair is refused here, before the lock
        shape = update_fixture.check_shape(args.update_shape, sides['baseline']['version'], sides['candidate']['version'])
    approval = approval_binding(binding_bytes, args.flow, args.cases, answers_bytes, sides['candidate'], sides.get('baseline'), args.windows_local,
                                update_shape=shape, distro=args.distro)
    if 'SC10' in args.cases:
        import sc10
        sc10.approved_bytes(args.worktree, sc10.PROBE_SHA256)
    review = verify_review(BASE, args.review, approval)
    return {'binding': binding, 'answers': answers, 'sides': sides, 'approval': approval, 'review': review, 'root': str(root)}


def merge_manifest(path, owned):
    """Write A4's in-memory keys and the union of the shared id lists; adopt every other key from disk.
    Driver-owned values keep their object identity in memory, so later in-place mutations (A4's dict)
    reach disk on the next save."""
    def change(disk):
        if disk.get('token') != owned.get('token'):
            raise ValueError('Ownership manifest token changed')
        for key in DRIVER_KEYS:
            if key in owned:
                disk[key] = owned[key]
        for key in UNION_KEYS:
            rows = list(disk.get(key) or [])
            rows += [v for v in owned.get(key) or [] if v not in rows]
            disk[key] = rows
    disk = update_manifest(path, change)
    for key, value in disk.items():
        if key not in DRIVER_KEYS:
            owned[key] = value


def probe_marker(script):
    """A fixed printable line of the probe script that a Windows command line carries unchanged (W1 (아))."""
    # The native class is shared with bootstrap launches. Use the invocation in
    # probe.ps1 only, never a C# declaration from native.ps1.
    marker = '$s=[DevboxObservation]::Observe([string]$a.jobName,[uint32]$a.pid'
    if marker not in script:
        raise ValueError('No distinct Windows observation probe marker')
    return marker


PENDING = 'Not executed in this run'


def classify(error, journal=lambda: []):
    """(status, reason, failure) for an error that ended a case or a group of cases.

    A step failure is FAIL with its own failure (interop attribution applies in evidence.record); a guard
    refusal, an unexpected tool screen or a missing precondition is NOT_RUN; anything else is FAIL.
    """
    if isinstance(error, wsl_daemon.StepFailed):
        return 'FAIL', 'Step failed: ' + str(error)[:500], error.failure
    if isinstance(error, agents_live.StopPrompt):
        return 'NOT_RUN', ev.reason('R-PROMPT') + ' (' + str(error)[:120] + ')', None
    if isinstance(error, agents_live.Refused):
        return 'NOT_RUN', 'Harness guard refused: ' + str(error)[:300], None
    if isinstance(error, Unavailable):
        return 'NOT_RUN', 'Precondition unavailable: ' + str(error)[:500], None
    return 'FAIL', '%s: %s' % (type(error).__name__, str(error)[:500]), ev.failure(
        'case', error, stderr=getattr(error, 'stderr', None), journal=journal(), timeout=timed_out(error))


def a6_decision(outcome):
    """A6 (matrix S6 묶음 A6, changes §5): every teardown step passed or was not needed, nothing retained,
    the prod comparison PASS, and the fresh accept-absent proof (native acceptAbsent and WSL) PASS."""
    absent = outcome.get('acceptAbsentAfter') or {}
    problems = []
    if (outcome.get('prodComparison') or {}).get('status') != 'PASS':
        problems.append('prod comparison is not PASS')
    if outcome.get('retainedResources'):
        problems.append('resources retained')
    if any(row.get('status') not in ('PASS', 'NOT_RUN') for row in outcome.get('cleanup', [])):
        problems.append('a teardown step failed')
    if absent.get('status') != 'PASS' or (absent.get('native') or {}).get('acceptAbsent') is not True or not absent.get('wsl'):
        problems.append('the accept-absent proof after cleanup failed')
    if not any(row.get('action') == 'windows' and row.get('status') == 'PASS' for row in outcome.get('cleanup', [])):
        problems.append('the owned native uninstall did not pass')
    return ('PASS', None) if not problems else ('FAIL', '; '.join(problems))


def m4_decision(outcome, native_flow):
    """M4: prod unchanged and nothing retained. A WSL-only run proves only the WSL half (R-IOP½)."""
    absent = outcome.get('acceptAbsentAfter') or {}
    clean = ((outcome.get('prodComparison') or {}).get('status') == 'PASS' and not outcome.get('retainedResources')
             and all(row.get('status') in ('PASS', 'NOT_RUN') for row in outcome.get('cleanup', [])) and absent.get('status') == 'PASS')
    if not clean:
        return 'FAIL', 'Prod changed, resources retained or the accept-absent proof failed', None
    if native_flow:
        return 'PASS', None, None
    return 'NOT_RUN', ev.reason('R-IOP½'), ['wsl']


def tmux_decision(before, after):
    """K1 추가(tmux 업그레이드), Linux half. A missing precondition (the user's change) is NOT_RUN, never FAIL."""
    version = lambda text: tuple(int(x) for x in re.findall(r'\d+', text or '')[:2]) or (0,)
    on = lambda text: (text or '').split()[-1:] in (['on'], ['always'])
    if version(before.get('version')) >= (3, 5):
        return 'NOT_RUN', 'Precondition: the running owned tmux server was not on the old (<3.5) version before the restart'
    if version(after.get('version')) < (3, 5):
        return 'NOT_RUN', 'Precondition: after the restart the host tmux is still <3.5 (the user change was not made)'
    if on(before.get('extendedKeys')) or not on(after.get('extendedKeys')):
        return 'FAIL', 'extended-keys was on before the restart, or devbox did not turn it on after it'
    return 'PASS', None


class DaemonOps:
    """The owned accept setup/doctor for daemon_rows (wsl_daemon with the candidate's own scripts)."""

    def __init__(self, session):
        self.s = session

    def setup(self, trigger):
        t0 = time.time()
        return wsl_daemon.setup(self.s.load(), 'candidate', trigger, self.s.scripts['candidate'], journal=lambda: self.s.journal_since(t0))

    def startup_doctor(self, sampled=False):
        t0 = time.time()
        return wsl_daemon.startup_doctor(self.s.load(), 'candidate', self.s.scripts['candidate'], sampler=wsl_daemon.Sampler() if sampled else None,
                                         journal=lambda: self.s.journal_since(t0))


def native_command(windows, script, params):
    """The -Command text for a reviewed helper: the file read and run as a script block, each parameter quoted. The
    execution policy is never set, overridden or bypassed by flag."""
    quote = lambda value: "'" + str(value).replace("'", "''") + "'"
    parts = ['& ([ScriptBlock]::Create([IO.File]::ReadAllText(' + quote(windows(BASE / script)) + ')))']
    helpers = ('native-lifecycle.ps1', 'native-window.ps1', 'native-cdp.ps1', 'native-mcp-app.ps1')
    for key, value in {**params, **({'HelperRoot': windows(BASE)} if script in helpers else {})}.items():
        if not re.fullmatch('[A-Za-z0-9]+', key):
            raise ValueError('Invalid helper parameter name')
        parts.append('-' + key + ' ' + quote(value))
    return '[Console]::OutputEncoding=New-Object Text.UTF8Encoding; ' + ' '.join(parts)


class NativeOps:
    """Windows operations for daemon_rows and w1_windows, built only in the Windows flows."""

    def __init__(self, session):
        self.s = session

    def stop_owned(self):
        return self.s.native('native-lifecycle.ps1', Action='stop-owned', Ownership=self.s.windows(self.s.ownership))

    def assert_stopped(self):
        return self.s.native('native-lifecycle.ps1', Action='assert-stopped', Ownership=self.s.windows(self.s.ownership))

    def launch(self):
        self.s.launched = True
        return self.s.native('native-lifecycle.ps1', Action='launch', Ownership=self.s.windows(self.s.ownership))

    def sc2(self, record, clock=time):
        """C1 (1.0.1): the SC2 lines of one launch record's stderr log, start phases included (evidence.wait_sc2). Recorded
        only, so a failed read is kept as its error."""
        try:
            return wait_sc2(Path(command(['wslpath', '-u', record['stderr']]).stdout.strip()), clock=clock)
        except Exception as error:
            return {'error': redact_text(str(error), 400)}

    def settings_drvfs(self):
        import w1_windows
        return w1_windows.drvfs(self.s.load()['nativePreflight']['appLocalData']) / 'settings.json'

    def stage_drvfs(self):
        return self.s.stage_dir

    def install_drvfs(self):
        import w1_windows
        return w1_windows.drvfs(self.s.load()['nativePreflight']['installPath'])

    def window_agent(self, seconds):
        """A8: the long-lived owned window agent (native-window.ps1): one command per stdin line, one JSON line back."""
        from common import LineProcess
        params = {'Ownership': self.s.windows(self.s.ownership), 'WaitSeconds': seconds}
        return LineProcess(native_command(self.s.windows, 'native-window.ps1', params), limit=700 if seconds == 800 else 64)

    def console_windows(self, nonce, marker, seconds):
        return self.s.native('native-observe.ps1', timeout=seconds + 10, Action='console-windows', Nonce=nonce,
                             ProbeMarker=marker, WatchSeconds=seconds, IntervalMs=250)

    def console_watch(self, nonce, seconds):
        """I3: one long-lived read-only watcher (native-observe.ps1 -Action console-watch); W1 closes its stdin to stop it."""
        import w1_windows
        from common import LineProcess
        interval = w1_windows.WATCH['intervalMs']
        params = {'Action': 'console-watch', 'Nonce': nonce, 'WatchSeconds': seconds, 'IntervalMs': interval}
        return LineProcess(native_command(self.s.windows, 'native-observe.ps1', params), limit=seconds * 1000 // interval + 100)

    def stop_exact(self, label, pid, creation):
        from common import stop_exact
        return stop_exact(label, pid, creation)
