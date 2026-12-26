"""Validate an owned request and exchange one length-bounded frame on the private instance socket."""
import agents_live
import json
import os
import re
import socket
import stat
import struct
import time
from common import rpc_deadline, trust_context
from pathlib import Path


READ_ONLY = {'system.info', 'projects.list', 'runtime.get', 'runtime.runs', 'system.doctor', 'agents.list', 'agents.get', 'agents.usage',
             'agents.discard_check', 'agents.changes', 'agents.cleanup_candidates', 'logs.search', 'search.notes'}
OWNED_MUTATIONS = {'projects.add', 'projects.trust_preview', 'projects.trust_approve', 'runtime.start', 'runtime.stop', 'agents.create',
                   'agents.send', 'agents.resume', 'agents.review', 'agents.merge', 'agents.discard', 'agents.cleanup', 'terminal.create',
                   'terminal.close'}
PROFILES = {'claude', 'codex', 'opencode', 'pi', 'antigravity', 's7-shell'}
# The operations the harness previews (fix round 1 item 5); launch, test and pr are never sent.
TRUST_OPERATIONS = {'create', 'run', 'cleanup', 'discard', 'merge'}
# M9: written to disk before a claude/codex agents.create, so a lost reply still counts as the observation.
PENDING = 'pending'
FIXED_RUN_DEFS = ('s7sv1', 's7w1a', 's7w1b', 's7w1e', 's7w1h', 's7w1u', 's7w1x')
CL_PROJECTS = ('P-CL', 'P-SUB')
TITLE = re.compile('s7-[a-z0-9-]{1,40}')
RUN_ID = re.compile('[0-9a-f]{32}')
def _exact(params, keys, what):
    if not isinstance(params, dict) or set(params) != set(keys):
        raise ValueError(what + ': exactly ' + ','.join(sorted(keys)))


def _int(value, low, high):
    return type(value) is int and low <= value <= high


def project_id(m, name):
    return (m.get('projectIdByName') or {}).get(name)


def cl_project_ids(m):
    return [i for i in (project_id(m, name) for name in CL_PROJECTS) if i]


def discard_expect(check):
    """The app's mapping (useReviewAction.ts): fingerprint becomes discardFingerprint, left out when null."""
    expect = {'headOid': check['headOid'], 'unmergedCommits': check['unmergedCommits']}
    if check.get('fingerprint') is not None:
        expect['discardFingerprint'] = check['fingerprint']
    return expect


def authorize(m, method, params):
    """Every call names only resources this run created or recorded (changes §10); anything else refuses."""
    params = {} if params is None else params
    agents = m.get('agentIds', [])
    runs = m.get('runIds', [])
    projects = m.get('projectIds', [])
    if method in ('system.info', 'projects.list', 'system.doctor'):
        _exact(params, (), method)
    elif method == 'runtime.get':
        _exact(params, ('runId',), method)
        if params['runId'] not in runs:
            raise ValueError('runtime.get limited to owned runs')
    elif method == 'runtime.define':
        from fixture import validate_plan
        from view_fixture import run_definitions
        validate_plan(m)
        if m.get('pfCase') != 'runView' or params not in run_definitions(m):
            raise ValueError('Only fixed runView definitions may be saved')
    elif method == 'runtime.runs':
        limit = params.get('limit', 100)
        if set(params) - {'projectId', 'limit'} or params.get('projectId') not in projects or not _int(limit, 1, 100):
            raise ValueError('runtime.runs limited to an owned project')
    elif method == 'agents.list':
        if params != {} and (set(params) != {'includeClosedHours'} or not _int(params['includeClosedHours'], 0, 168)):
            raise ValueError('agents.list takes {} or {includeClosedHours: 0..168}')
    elif method in ('agents.get', 'agents.usage', 'agents.discard_check', 'agents.resume', 'agents.changes', 'agents.review'):
        _exact(params, ('id',), method)
        allowed = m.get('clAgentIds', []) if method in ('agents.changes', 'agents.review') else agents
        if params['id'] not in allowed:
            raise ValueError(method + ' limited to recorded owned agents')
    elif method == 'agents.cleanup_candidates':
        _exact(params, ('projectId',), method)
        if params['projectId'] not in projects:
            raise ValueError('cleanup candidates limited to owned projects')
    elif method == 'logs.search':
        _exact(params, ('sources', 'query', 'regex', 'limit'), method)
        sources = params['sources']
        if (not isinstance(sources, list) or not 1 <= len(sources) <= 4
                or any(not isinstance(s, dict) or set(s) != {'kind', 'runId'} or s['kind'] != 'run' or s['runId'] not in runs for s in sources)
                or not isinstance(params['query'], str) or len(params['query']) > 200 or params['regex'] is not False or not _int(params['limit'], 1, 100)):
            raise ValueError('logs.search limited to owned runs, a plain query and a bounded limit')
    elif method == 'search.notes':
        _exact(params, ('text', 'limit'), method)
        if params['text'] != 's7-nt1-' + m['nonce'] or not _int(params['limit'], 1, 50):
            raise ValueError('search.notes limited to the owned NT1 text')
    elif method == 'projects.add':
        _exact(params, ('path',), method)
        if params['path'] not in (m.get('projectPaths') or {}).values():
            raise ValueError('projects.add limited to the owned fixture projects')
    elif method == 'projects.trust_preview':
        # Fix round 1 item 5: the app's five keys (common.trust_context), naming only owned, recorded objects.
        _exact(params, ('id', 'operation', 'agentId', 'worktrees', 'worktree'), method)
        operation = params['operation']
        if params['id'] not in projects or operation not in TRUST_OPERATIONS:
            raise ValueError('Trust preview limited to owned projects and create/run/cleanup/discard/merge')
        try:
            same = trust_context(params['id'], operation, params['agentId'], params['worktrees'], params['worktree']) == params
        except (TypeError, ValueError):
            same = False
        task = (m.get('agents') or {}).get(params['agentId']) or {} if isinstance(params['agentId'], str) else {}
        listed = ((m.get('lastCandidates') or {}).get(params['id']) or {}).get('worktrees') or []
        if (not same or (operation == 'create' and params['worktree'] is not True)
                or (operation in ('discard', 'merge') and (params['agentId'] not in agents or task.get('projectId') != params['id']))
                or (operation == 'merge' and params['agentId'] not in m.get('clAgentIds', []))
                or (operation == 'cleanup' and (params['id'] not in cl_project_ids(m) or not set(params['worktrees']) <= set(listed)))):
            raise ValueError('Trust preview context must be the app\'s params for an owned, recorded object')
    elif method == 'projects.trust_approve':
        _exact(params, ('id', 'expectedCanonicalPath', 'expectedDigest', 'expectedScopeVersion'), method)
        last = (m.get('lastPreview') or {}).get(params['id'])
        if params['id'] not in projects or not last or {k: params[k] for k in last} != last:
            raise ValueError('Trust approval must equal the last preview of that owned project')
    elif method == 'runtime.start':
        _exact(params, ('projectId', 'id'), method)
        defs = [d for d in (m.get('a4ServiceId'), *FIXED_RUN_DEFS) if d]
        if params['projectId'] not in projects or params['id'] not in defs:
            raise ValueError('runtime.start limited to owned run definitions')
    elif method == 'runtime.stop':
        _exact(params, ('runId',), method)
        if params['runId'] not in runs:
            raise ValueError('runtime.stop limited to owned runs')
    elif method == 'agents.create':
        _exact(params, ('projectId', 'title', 'profile', 'worktree', 'prompt', 'branch'), method)
        nonce = m['nonce']
        if (params['projectId'] not in projects or not isinstance(params['title'], str) or not TITLE.fullmatch(params['title'])
                or params['profile'] not in PROFILES or params['worktree'] is not True
                or params['prompt'] not in agents_live.prompt_texts(nonce).values()
                or not isinstance(params['branch'], str) or not re.fullmatch('s7-' + re.escape(nonce) + '-[0-9]{1,3}', params['branch'])):
            raise ValueError('agents.create limited to an owned project, s7 title/branch, a listed profile and a fixed prompt')
        tool = params['profile']
        if tool in ('claude', 'codex'):
            answer = {'claude': 'Q1', 'codex': 'Q2'}[tool]
            observed = (m.get('trustObservation') or {}).get(tool)
            if (m.get('answers') or {}).get(answer) is not True and (observed or params['projectId'] != project_id(m, 'P-TOOLS')):
                raise ValueError(tool + ' tasks need ' + answer + ' beyond the one trust-observation task in P-TOOLS')
    elif method == 'agents.send':
        _exact(params, ('id', 'text'), method)
        if params['id'] not in agents or params['text'] not in agents_live.send_texts(m['nonce']):
            raise ValueError('agents.send limited to recorded agents and the fixed texts')
    elif method == 'agents.merge':
        _exact(params, ('id', 'strategy', 'message', 'expect'), method)
        last = (m.get('lastChanges') or {}).get(params['id'])
        if (params['id'] not in m.get('clAgentIds', []) or params['strategy'] not in ('squash', 'merge') or params['message'] is not None
                or not last or params['expect'] != last):
            raise ValueError('agents.merge limited to CL agents with the last agents.changes head/base oids')
    elif method == 'agents.discard':
        _exact(params, ('id', 'expect'), method)
        last = (m.get('lastDiscardCheck') or {}).get(params['id'])
        if params['id'] not in agents or not last or params['expect'] != discard_expect(last):
            raise ValueError('agents.discard expect must equal the last discard_check of that agent')
    elif method == 'agents.cleanup':
        _exact(params, ('projectId', 'worktrees', 'branches'), method)
        last = (m.get('lastCandidates') or {}).get(params['projectId'])
        if (params['projectId'] not in cl_project_ids(m) or not last or not isinstance(params['worktrees'], list) or not isinstance(params['branches'], list)
                or not all(isinstance(v, str) for v in params['worktrees'] + params['branches'])):
            raise ValueError('agents.cleanup limited to CL projects and the last candidates read')
        # A folder listed for its submodules may be selected (CL3's refusal path, cleanup.rs:282-304); its
        # branch only together with it, as the product allows.
        held = set(params['worktrees']) & set(last.get('submodules', []))
        held_branches = {row.get('branch') for i, row in (m.get('agents') or {}).items()
                         if i in m.get('clAgentIds', []) and row.get('worktreePath') in held}
        if (not set(params['worktrees']) <= set(last['worktrees']) | set(last.get('submodules', []))
                or not set(params['branches']) <= set(last['branches']) | held_branches):
            raise ValueError('agents.cleanup limited to CL projects and the last candidates read')
    elif method == 'terminal.create':
        _exact(params, ('projectId', 'cwd', 'title'), method)
        if params != {'projectId': project_id(m, 'P-SUB'), 'cwd': (m.get('projectPaths') or {}).get('P-SUB'), 'title': 's7-cl3'} or not params['projectId']:
            raise ValueError('terminal.create limited to the owned P-SUB terminal')
    elif method == 'terminal.close':
        _exact(params, ('id',), method)
        if params['id'] not in m.get('terminalIds', []):
            raise ValueError('terminal.close limited to recorded terminals')
    else:
        raise ValueError('RPC method not allowed: ' + method)


def hello(m):
    """The Hello frame for the running phase: `m['phaseVersion']`, set by the driver (rc.1 needs an exact match)."""
    version = m.get('phaseVersion')
    if not isinstance(version, str) or not version:
        raise ValueError('Phase version unset; the driver sets it before any RPC')
    return {'type': 'hello', 'version': version, 'protocol': 1, 'client': 'cli', 'instance': 'accept'}


def rpc(m, method, params=None):
    params = {} if params is None else params
    authorize(m, method, params)
    timeout = rpc_deadline(method)
    endpoint = Path(f'/run/user/{os.getuid()}/devbox-accept.sock')
    if endpoint.is_symlink() or not stat.S_ISSOCK(endpoint.lstat().st_mode) or endpoint.lstat().st_uid != os.getuid():
        raise ValueError('Exact owned accept socket required')
    frame = hello(m)
    version = frame['version']
    with socket.socket(socket.AF_UNIX) as sock:
        deadline = time.monotonic() + timeout
        sock.settimeout(timeout)
        sock.connect(str(endpoint))

        def send(value):
            body = json.dumps(value).encode()
            sock.sendall(struct.pack('<IBI', len(body) + 5, 0, 0) + body)

        def exact(n):
            out = b''
            while len(out) < n:
                remaining = deadline - time.monotonic()
                if remaining <= 0:
                    raise TimeoutError('RPC whole-request deadline')
                sock.settimeout(remaining)
                part = sock.recv(n - len(out))
                if not part:
                    raise RuntimeError('RPC closed')
                out += part
            return out

        def receive():
            length = struct.unpack('<I', exact(4))[0]
            if not 5 <= length <= 1024 * 1024:
                raise ValueError('Frame size')
            body = exact(length)
            if body[0] != 0:
                raise ValueError('Unexpected diagnostic frame')
            return json.loads(body[5:])

        send(frame)
        welcome = receive()
        if (welcome.get('type'), welcome.get('protocol'), welcome.get('version')) != ('welcome', 1, version):
            raise ValueError('No matching accept Welcome')
        send({'type': 'request', 'id': 1, 'method': method, 'params': params})
        for _ in range(64):
            value = receive()
            if value.get('type') == 'response' and value.get('id') == 1:
                if 'error' in value:
                    raise RpcError(value['error'])
                return value['result']
        raise ValueError('Too many unrelated frames')


class RpcError(RuntimeError):
    """A daemon error reply; `code` is the product's error code (e.g. agents.awaiting_input)."""

    def __init__(self, error):
        self.error = error if isinstance(error, dict) else {'message': str(error)}
        self.code = self.error.get('code')
        super().__init__(json.dumps(self.error, ensure_ascii=False)[:800])
