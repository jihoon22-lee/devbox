"""Prove one installed, uninstrumented MCP Apps conversation in the owned accept channel."""
from concurrent.futures import ThreadPoolExecutor, wait
import json
import os
from pathlib import Path
import re

from common import dump, require_lock
import evidence
import fixture
from mcp_requests import Exercise
import pf_windows
import view_fixture

STEPS = ('connected', 'result', 'isolated', 'resource', 'draftDenied', 'callDenied', 'returned',
         'approved', 'confirmed', 'closed', 'chat', 'draftAdded', 'draftOnly', 'disconnected', 'cleanup')
REASONS = {'ownership', 'desktop-input', 'window', 'unavailable', 'timeout', 'ambiguous', 'input',
           'selection', 'unexpected', 'approval', 'marker', 'profile', 'script'}


def _actions(*phases):
    """A main-window action or a release of a fixture request has an owner check."""
    return {phase + suffix for phase in phases for suffix in ('', '-after')}


_CONNECT = _actions('tools', 'inspector', 'command', 'arguments', 'folder', 'connect', 'approve-command') | {
    'tools-panel', 'wait-tool'}
_RESULT = _actions('select-tool', 'call-tool') | {'tool-input', 'wait-result'}
_OPEN = _actions('open-view') | {'wait-view', 'check-browser'}
_RETURN = _actions('return-result') | {'wait-close'}
_CLOSE = _RETURN | _actions('disconnect') | {'wait-disconnect'}
PHASES = {
    'connected': _CONNECT | {'prepare', 'initial-idle', 'owner-check', 'uia', 'settle', 'initial-markers'},
    'result': _RESULT,
    'isolated': _OPEN,
    'resource': _actions('read-resource'),
    'draftDenied': _actions('propose-draft', 'refuse-draft'),
    'callDenied': _actions('request-call', 'refuse-call'),
    'returned': _RETURN,
    'approved': _OPEN | _actions('request-call', 'approve-call'),
    'confirmed': {'wait-confirmation', 'confirm-marker'},
    'closed': _CLOSE,
    'chat': _actions('agents', 'new-task', 'chat-profile', 'chat-location', 'chat-project',
                     'chat-mode', 'chat-prompt', 'start-chat') | {'wait-chat-marker', 'wait-chat-card'},
    'draftAdded': _CONNECT | _RESULT | _OPEN | _actions('propose-draft', 'draft-recipient',
                                                      'review-draft', 'approve-draft') | {'wait-draft'},
    'draftOnly': _CLOSE | _actions('agents', 'draft-tab') | {'draft-editor'},
    'disconnected': {'verify-disconnect'},
    'cleanup': {'cleanup'},
}


def valid_evidence(row, pid):
    """Allow a complete success or a prefix ending at the first failed operation."""
    if (not isinstance(row, dict) or type(row.get('appPid')) is not int or row['appPid'] != pid
            or not isinstance(row.get('checks'), dict) or set(row['checks']) != set(STEPS)):
        return False
    fields = {'appPid', 'checks'}
    flags = [row['checks'][name] for name in STEPS]
    if not all(type(flag) is bool for flag in flags):
        return False
    if all(flags):
        return row.keys() == fields
    failed = row.get('failure')
    first = flags.index(False)
    return (not any(flags[first:]) and row.keys() == fields | {'failure'} and isinstance(failed, dict)
            and failed.keys() == {'step', 'phase', 'reason'} and failed['step'] == STEPS[first]
            and isinstance(failed['phase'], str) and failed['phase'] in PHASES[STEPS[first]]
            and isinstance(failed['reason'], str) and failed['reason'] in REASONS)


def _read(session, name):
    path = session.evidence / (name + '-candidate.json')
    if path.is_symlink() or not path.is_file() or path.stat().st_size > 262144:
        raise ValueError('Missing candidate evidence')
    return json.loads(path.read_text())


class _McpOwner(view_fixture.McpStage):
    """Admission also fixes the completed phase and seal. Advance only the observed chat."""

    @staticmethod
    def _snapshot(m):
        # agents.list may add terminal IDs only for the one already observed chat.
        for key, details in m['agents'].items():
            if (m['agentIds'] != [key] or set(details) != {'terminalIds', 'sessionIds'} or details['sessionIds'] != []
                    or not isinstance(details['terminalIds'], list) or not all(isinstance(t, str) for t in details['terminalIds'])):
                raise ValueError('Unexpected MCP Apps agent metadata')
        return view_fixture.manifest_text(dict(m, agents={}))

    def registered(self, candidate, project):
        self.expected = self._snapshot(dict(candidate, projectIds=[project['id']], projectIdByName={'P-TOOLS': project['id']}))

    def record_chat(self, path, change):
        # Only pf_windows.record_chat can advance the task ID and its first generation.
        self.update(path, change)


def _candidate(session):
    candidate = session.binding['candidate']
    sha = session.args.candidate_sha
    if (not evidence.mcp_app_run(session.flow_name, session.cases, session.answers)
            or session.installed is not True or session.launched is not True
            or any(session.matrix['cases'][key]['status'] != 'PASS' for key in ('A1', 'A2'))
            or session.matrix['cases']['A2']['measurement']['instrumented'] is not False
            or any(session.matrix['gates'][key]['status'] != 'PASS' for key in evidence.gates_for('fresh','MCPAPP'))
            or candidate['sha'] != sha or session.binding.get('baseline') is not None):
        raise ValueError('Expected the installed MCP Apps candidate')
    manifest = Path(session.ownership)
    if manifest.parent != session.evidence or not re.fullmatch(r'ownership-owned-[0-9a-f]{12}\.json', manifest.name):
        raise ValueError('Unexpected MCP Apps ownership record')
    m = session.mcp_stage.read(manifest) if hasattr(session, 'mcp_stage') else view_fixture.read_mcp_manifest(manifest)
    preflight = m['nativePreflight']
    artifact = m['linuxArtifacts']['candidate']
    proof = _read(session, 'instance-proof')
    install = session.local + '\\DevboxAccept-s7-' + session.token
    if (m.get('mcpApps') is not True or manifest != session.evidence / ('ownership-' + m['token'] + '.json')
            or manifest.resolve(strict=True) != manifest or m['sourceSha'] != sha
            or m['phase'] != 'candidate' or m['phaseSha'] != sha or m['phaseVersion'] != candidate['version']
            or m['fixtureRootAbsentBefore'] is not True or preflight['acceptAbsent'] is not True
            or preflight['sourceSha'] != sha or preflight['channel'] != 'accept' or preflight['installPath'] != install
            or preflight['windowsRoot'] != m['windowsRoot'] or artifact['source_sha'] != sha
            or artifact['version'] != candidate['version'] or proof['binarySha256'] != artifact['sha256']
            or proof['runningBinaryPinned'] is not True or proof['instance'] != 'accept'
            or proof['status'] != 'PASS' or proof['phase'] != 'candidate' or proof['sourceSha'] != sha
            or m.get('mcpRuntimeSealed') is not True or not isinstance(m.get('mcpRuntimeIdentity'), dict)
            or proof['staged']['vaultPath'] != m['vaultPath']
            or proof['staged']['mcpRuntimeIdentity'] != m['mcpRuntimeIdentity']
            or proof['version'] != candidate['version'] or m['agentIds'] or m['projectIds']
            or m.get('projectIdByName') or m.get('chatGeneration') is not None):
        raise ValueError('Changed MCP Apps ownership')
    launch = _read(session, 'native-launch')
    pid = launch['pid']
    if (type(launch['cdpPort']) is not int or launch['cdpPort'] != 0 or launch['updateFixture'] not in ('', None)
            or launch['executable'] != install + '\\Devbox.exe' or not launch['startedUtc']
            or not evidence.visible_paint(pid, _read(session, 'sc2')['firstDataPainted'])):
        raise ValueError('Expected an uninstrumented visible candidate launch')
    fixture.verify_staged(m)
    view_fixture.mcp_source(session.args.worktree, sha)
    if any(view_fixture.mcp_outputs(m)):
        raise ValueError('MCP Apps output already present')
    return m, pid


def _register(session, m):
    owner = session.mcp_owner = _McpOwner(session.evidence, m)
    owner.read(session.ownership)
    pf_windows.quiet_projects(session.rpc, {})
    owner.read(session.ownership)
    path = m['projectPaths']['P-TOOLS']
    project = session.rpc('projects.add', {'path': path})
    if project['path'] != path or not re.fullmatch('[0-9a-f]{32}', project['id']):
        raise ValueError('Changed project')
    owner.registered(m, project)
    owner.read(session.ownership)
    pf_windows.quiet_projects(session.rpc, {project['id']: path})
    owned = owner.read(session.ownership)
    if (owned['token'] != m['token'] or owned['projectIds'] != [project['id']]
            or owned['projectIdByName'] != {'P-TOOLS': project['id']} or owned['agentIds']
            or owned['mcpInputIdentity'] != m['mcpInputIdentity']):
        raise ValueError('Unexpected project registration')
    fixture.verify_staged(owned)
    if any(view_fixture.mcp_outputs(owned)):
        raise ValueError('Existing operation')
    return project


def _operate(session, project, token):
    """Record an exact task as soon as it appears, including on helper timeout.

    Only the app starts the chat. The observer reads agents.list, which the
    existing owned RPC authorizes, and keeps no other conversation data.
    """
    session.mcp_owner.read(session.ownership)
    ownership = session.windows(session.ownership)
    try:
        with ThreadPoolExecutor(max_workers=1) as executor:
            def invoke():
                return session.native('native-mcp-app.ps1', Ownership=ownership, timeout=300)
            future = executor.submit(invoke)
            while not wait([future], timeout=0.5).done:
                task = pf_windows.record_chat(session, project, mcp_owner=token)
                if task and (task.get('chat') or {}).get('generation') == 1:
                    break
            row = future.result()
    finally:
        # Runs after the native operation returns or times out. Never adopt
        # another task in place of the one seen while UI automation ran.
        task = pf_windows.record_chat(session, project, mcp_owner=token)
    return row, task


def _failure_summary(failure):
    return 'MCP Apps: {step}/{phase} ({reason})'.format(**failure)


def _check(session, before, project, row, task):
    owned = session.mcp_owner.read(session.ownership)
    if (owned['token'] != before['token'] or owned['sourceSha'] != before['sourceSha']
            or owned['mcpInputIdentity'] != before['mcpInputIdentity']
            or owned['projectIdByName'] != {'P-TOOLS': project['id']}
            or owned['projectIds'] != [project['id']] or owned['agentIds'] != ([task['id']] if task else [])):
        raise ValueError('Changed MCP Apps identity')
    current = session.rpc('projects.list')['items']
    session.mcp_owner.read(session.ownership)
    if (len(current) != 1 or current[0]['id'] != project['id'] or current[0]['path'] != project['path']
            or session.rpc('runtime.runs', dict(projectId=project['id'], limit=1))['items']):
        raise ValueError('Unexpected project or run list')
    session.mcp_owner.read(session.ownership)
    fixture.verify_staged(owned)
    confirmed, sent = view_fixture.mcp_outputs(owned)
    checks = row['checks']
    if confirmed != checks['confirmed'] or sent != checks['chat'] or bool(task) != sent:
        raise ValueError('Missing or unexpected MCP Apps receipt')
    if task:
        chat = task['chat']
        if (task['state'] != 'waiting' or chat['process'] != 'on' or chat['unknown'] is not False
                or type(chat['waiting']) is not int or chat['waiting'] != 0 or owned['chatGeneration'] != 1):
            raise ValueError('The synthetic permission or queue changed')
    report = dict(row, instructions=int(sent), confirmedOnce=confirmed, scriptSha256=view_fixture.MCP_SHA256)
    if 'failure' not in row:
        return report, 'PASS', None
    failure = row['failure']
    status = 'NOT_RUN' if failure['reason'] in ('desktop-input', 'unavailable') else 'FAIL'
    return report, status, _failure_summary(failure)


def run(session):
    require_lock()
    try:
        m, pid = _candidate(session)
        project = _register(session, m)
    except Exception:
        # Neither native/RPC errors nor unvalidated paths belong in the evidence.
        if hasattr(session, 'mcp_owner'):
            try:
                session.mcp_owner.read(session.ownership)
            except ValueError:
                session.mcp_profile_state = 'unverified'
        raise ValueError('MCP Apps candidate, ownership or fixture validation failed') from None
    # The native helper can open a view and disappear before returning even
    # one check. Reserve this attempt before handing it the desktop. The
    # marker survives interruption and never authorizes another invocation.
    session.mcp_profile_state = 'unverified'
    failure = None
    try:
        with (session.evidence / 'mcp-app-attempt.json').open('x', encoding='ascii') as receipt:
            json.dump({'appPid': pid, 'status': 'NOT_PROVEN'}, receipt)
            receipt.flush()
            os.fsync(receipt.fileno())
        exercise = Exercise(session.evidence, m['token'])
        row, task = _operate(session, project, m['token'])
        if not valid_evidence(row, pid):
            raise ValueError('Invalid native result')
        failure = row.get('failure')
        report, status, reason = _check(session, m, project, row, task)
        phase = failure.get('phase') if failure else None
        report['releasedSignals'] = exercise.verify(
            row['checks'], opening=phase in _OPEN,
            reconnecting=row['checks']['chat'] and phase in (_CONNECT | _RESULT))
    except Exception:
        report, status, reason = {'invalidEvidence': True}, 'FAIL', 'MCP Apps operation or receipt check failed'
        # A marker can arrive before its UI acknowledgement. Keep only the
        # validated diagnostic. No check or cleanup claim survives a mismatch.
        if failure:
            report['failure'] = failure
            reason += ' (' + _failure_summary(failure) + ')'
    name = 'cases/MCPAPP.json'
    dump(session.evidence / name, report)
    # Only a validated prefix before the first Open-McpExample, or the final
    # check over all three profiles, can settle the separate cleanup proof.
    # Even a successful Return can be immediately followed by another Open.
    if 'checks' in report:
        if report['checks']['result'] is False:
            session.mcp_profile_state = 'not-opened'
        elif report['checks']['cleanup'] is True:
            session.mcp_profile_state = 'verified-closed'
    session.case_result('MCPAPP', status, [name], reason, surface='installed-native')
