#!/usr/bin/env python3
"""Owned accept-instance proof, bounded RPC, seal/reseal and exact cleanup (changes §10-§11).
Only main's recovery actions accept a fixture root that lstat proves absent (Ruling 88)."""
import argparse
import hashlib
import fixture
import view_fixture
import json
import os
import shutil
import signal
import subprocess
import time
from common import agent_scope_of, dump, redact_text, require_lock, run_checked, update_manifest
from fixture import (
    HOME, MARKER, TOKEN, UNIT, accept_paths, accept_runtime_units, check_root, fixture_root,
    parent_candidates, systemd_env, verify_staged,
)
from installed_binary import installed_binary
from owned_rpc import (
    OWNED_MUTATIONS, PENDING, PROFILES, READ_ONLY, RUN_ID, RpcError, authorize, cl_project_ids,
    discard_expect, hello, rpc,
)
from pathlib import Path


SETUP_MARKER = b'# Managed by devbox setup\n'
# setup.rs render_units names and the instance paths.conf drop-ins (setup.rs:27-125).
SETUP_UNITS = {'devbox-accept@.socket', 'devbox-accept@.service', 'devbox-accept-tmux@.service'}
SETUP_DROPINS = {'devbox-accept@accept.service.d', 'devbox-accept@accept.socket.d', 'devbox-accept-tmux@accept.service.d'}
INSTANCE_UNITS = ('devbox-accept@accept.service', 'devbox-accept@accept.socket', 'devbox-accept-tmux@accept.service')
TMUX_UNIT = 'devbox-accept-tmux@accept.service'
# N1 (Ruling 88): README §5's owned recovery, the only actions that accept a fixture root that lstat proves absent.
RECOVERY = ('seal', 'reseal', 'cleanup')


def command(*args):
    return run_checked(args, timeout=20, text=True, env=systemd_env()).stdout.strip()


def _append(m, key, value):
    rows = m.setdefault(key, [])
    if value not in rows:
        rows.append(value)


def record_reply(m, method, params, result):
    """The identities and replies later calls are judged against (changes §10). Pure: mutates m only."""
    if method == 'projects.add':
        names = {path: name for name, path in (m.get('projectPaths') or {}).items()}
        if not isinstance(result, dict) or not isinstance(result.get('id'), str) or params['path'] not in names:
            raise ValueError('projects.add reply without an id')
        m.setdefault('projectIdByName', {})[names[params['path']]] = result['id']
        _append(m, 'projectIds', result['id'])
    elif method == 'projects.trust_preview':
        m.setdefault('lastPreview', {})[params['id']] = {'expectedCanonicalPath': result['canonicalPath'], 'expectedDigest': result.get('digest'),
                                                          'expectedScopeVersion': result['scopeVersion']}
    elif method == 'agents.discard_check':
        m.setdefault('lastDiscardCheck', {})[params['id']] = {k: result.get(k) for k in ('headOid', 'unmergedCommits', 'fingerprint', 'hasSubmodules', 'dirtyFiles')}
    elif method == 'agents.changes':
        m.setdefault('lastChanges', {})[params['id']] = {'headOid': result['headOid'], 'baseOid': result['baseOid']}
    elif method == 'agents.cleanup_candidates':
        m.setdefault('lastCandidates', {})[params['projectId']] = {key: list(result.get(key) or []) for key in ('worktrees', 'branches', 'offBase', 'submodules')}
    elif method == 'runtime.runs':
        # runtime.runs is limited to an owned project: its runs are adopted before any runtime.get (S6 A4 rule).
        for item in (result or {}).get('items') or []:
            run_id = item.get('id') if isinstance(item, dict) else None
            if (isinstance(run_id, str) and item.get('projectId') == params['projectId'] and RUN_ID.fullmatch(run_id)
                    and item.get('unit') == 'devbox-accept-run-' + run_id + '.service'):
                _append(m, 'runIds', run_id)
                _append(m, 'runUnits', item['unit'])
    elif method == 'terminal.create':
        if not isinstance(result, dict) or not isinstance(result.get('id'), str):
            raise ValueError('terminal.create reply without an id')
        _append(m, 'terminalIds', result['id'])
    elif method == 'runtime.start':
        run_id, unit = result.get('id'), result.get('unit')
        if result.get('projectId') in m.get('projectIds', []) and isinstance(run_id, str) and RUN_ID.fullmatch(run_id) and unit == 'devbox-accept-run-' + run_id + '.service':
            _append(m, 'runIds', run_id)
            _append(m, 'runUnits', unit)
    if method in ('agents.create', 'agents.get', 'agents.send', 'agents.resume', 'agents.review', 'agents.discard', 'agents.merge') and isinstance(result, dict):
        agent_id = result.get('id')
        if method == 'agents.create':
            if not isinstance(agent_id, str) or result.get('projectId') != params['projectId']:
                raise ValueError('agents.create reply without the owned project')
            _append(m, 'agentIds', agent_id)
            if params['projectId'] in cl_project_ids(m):
                _append(m, 'clAgentIds', agent_id)
            if params['profile'] in ('claude', 'codex'):
                observed = m.setdefault('trustObservation', {})
                if observed.get(params['profile']) in (None, PENDING):
                    observed[params['profile']] = agent_id
        if agent_id in m.get('agentIds', []):
            row = m.setdefault('agents', {}).setdefault(agent_id, {'terminalIds': [], 'sessionIds': []})
            for key in ('projectId', 'profile', 'worktreePath', 'branch', 'state'):
                if result.get(key) is not None:
                    row[key] = result[key]
            if result.get('terminalId'):
                _append(row, 'terminalIds', result['terminalId'])
            if result.get('sessionId'):
                _append(row, 'sessionIds', result['sessionId'])
            if result.get('worktreePath'):
                _append(m, 'agentWorktrees', result['worktreePath'])
    if method == 'agents.list' and isinstance(result, dict):
        for item in result.get('items') or []:
            if isinstance(item, dict) and item.get('id') in m.get('agentIds', []) and item.get('terminalId'):
                _append(m['agents'].setdefault(item['id'], {'terminalIds': [], 'sessionIds': []}), 'terminalIds', item['terminalId'])


def rpc_owned(path, method, params=None, call=rpc):
    """Authorize against the on-disk manifest, call, then record the reply on disk before returning.

    M9: a claude or codex agents.create first writes the pending trust observation to disk (after authorize, so it
    cannot refuse the first create), so a reply lost after the product made the task still blocks a second one."""
    params = {} if params is None else params
    _, m = load_owned(path)
    authorize(m, method, params)
    tool = params.get('profile') if method == 'agents.create' else None
    if tool in ('claude', 'codex') and not (m.get('trustObservation') or {}).get(tool):
        update_manifest(path, lambda disk: disk.setdefault('trustObservation', {}).setdefault(tool, PENDING))
    result = call(m, method, params)
    record = lambda disk: record_reply(disk, method, params, result)
    if view_fixture.mcp_manifest(m):
        view_fixture.update_mcp_manifest(path, m, record)
    else:
        update_manifest(path, record)
    return result


def unit_state(name):
    result = subprocess.run(['systemctl', '--user', 'show', name, '-p', 'LoadState', '-p', 'ActiveState', '-p', 'SubState', '-p', 'MainPID', '-p', 'InvocationID', '-p', 'FragmentPath'],
                            capture_output=True, text=True, timeout=20, env=systemd_env())
    fields = dict(line.split('=', 1) for line in result.stdout.splitlines() if '=' in line)
    if result.returncode not in (0, 1) or (result.returncode and fields.get('LoadState') != 'not-found') or 'ActiveState' not in fields:
        raise RuntimeError('Cannot inspect exact unit: %s (systemctl exit %d: %s)' % (name, result.returncode, redact_text(result.stderr, 400)))
    return fields


def fingerprint():
    """Read-only prod channel identity: immutable files by hash, units by state, data roots by existence."""
    paths = [HOME / '.local/share/devbox/bin/devbox', HOME / '.config/devbox/config.toml', HOME / '.config/devbox/config.local.toml',
             HOME / '.config/devbox/prod/env', *[UNIT / p for p in ['devbox@.service', 'devbox@.socket', 'devbox-tmux@.service']]]
    files = []
    for path in paths:
        row = {'path': str(path), 'exists': path.exists() or path.is_symlink()}
        if path.is_symlink():
            row['symlink'] = os.readlink(path)
        elif path.is_file():
            st = path.stat()
            row.update(sha256=hashlib.sha256(path.read_bytes()).hexdigest(), mtimeNs=st.st_mtime_ns, size=st.st_size)
        files.append(row)
    roots = [{'path': str(p), 'exists': p.exists(), 'isDir': p.is_dir() and not p.is_symlink()}
             for p in [HOME / '.local/share/devbox/prod', HOME / '.local/state/devbox/prod', HOME / '.config/devbox']]
    units = {name: {k: v for k, v in unit_state(name).items() if k in ('LoadState', 'ActiveState', 'SubState', 'MainPID', 'InvocationID')}
             for name in ['devbox@prod.service', 'devbox@prod.socket', 'devbox-tmux@prod.service']}
    return {'files': files, 'roots': roots, 'units': units}


def load_owned(path):
    """The manifest, only when it names this run's own fixture root (M12: fixture.fixture_root(token), an lstat-proven
    0700 directory of this user) and that root holds the owner marker."""
    path, m, _ = owned_manifest(path)
    return path, m


def owned_manifest(path, absent_ok=False):
    """(path, m, root): load_owned's checks, where `root` is check_root's 'present', or 'absent' only with absent_ok.

    N1 (review 2 §3.3; Ruling 88): only main passes absent_ok, for RECOVERY. A root that lstat proves absent is then
    accepted. A root that exists is checked in full: a real 0700 directory of this user with the matching marker. The
    location checks run either way. The run, its RPC and its teardown keep load_owned."""
    path = Path(path)
    m = json.loads(path.read_text())
    token = m.get('token')
    root = Path(m['fixtureRoot'])
    if (m.get('channel') != 'accept' or not isinstance(token, str) or not TOKEN.fullmatch(token) or root != fixture_root(token)
            or path.name != 'ownership-' + token + '.json'):
        raise ValueError('Owned fixture location mismatch')
    return path, m, check_root(root, token, m['sourceSha'], absent_ok)


def instance_proof(m):
    """The accept daemon runs the exact pinned Linux artifact of the running phase for instance 'accept'."""
    expected = Path(f'/run/user/{os.getuid()}/devbox-accept.sock')
    if m['socketPath'] != str(expected) or expected.is_symlink() or not expected.is_socket() or expected.stat().st_uid != os.getuid():
        raise ValueError('Exact owned accept socket absent')
    staged = verify_staged(m)
    phase = m.get('phase')
    artifact = (m.get('linuxArtifacts') or {}).get(phase)
    if phase not in ('candidate', 'baseline') or not artifact or artifact['source_sha'] != m.get('phaseSha') or artifact['version'] != m.get('phaseVersion'):
        raise ValueError('Linux source/version mismatch for the running phase')
    state = unit_state('devbox-accept@accept.service')
    pid = int(state.get('MainPID', '0'))
    if pid <= 1 or state.get('ActiveState') != 'active':
        raise ValueError('Owned daemon is not active')
    with installed_binary(Path(m['acceptBinary']), artifact['sha256'], home=HOME) as (fd, target):
        pinned = os.fstat(fd)
        running = os.stat(f'/proc/{pid}/exe')
        if (pinned.st_dev, pinned.st_ino) != (running.st_dev, running.st_ino):
            raise ValueError('Running daemon does not use the exact pinned Linux artifact')
    kept = None
    baseline = (m.get('linuxArtifacts') or {}).get('baseline')
    if phase == 'candidate' and baseline:
        old = Path(m['acceptBinary']).parent / ('devbox-' + baseline['sha256'])
        if old.is_symlink():
            raise ValueError('Previous binary entry became a symlink')
        if old.is_file():
            kept = str(old)
    info = rpc(m, 'system.info')
    if info.get('instance') != 'accept' or info.get('dataDir') != str(HOME / '.local/share/devbox/accept'):
        raise ValueError('Daemon instance/data root mismatch')
    return {'status': 'PASS', 'phase': phase, 'sourceSha': m['phaseSha'], 'version': m['phaseVersion'], 'socket': str(expected),
            'verifiedTarget': target, 'binarySha256': artifact['sha256'], 'baselineBinaryKept': kept,
            'runningPid': pid, 'invocationId': state.get('InvocationID'), 'runningBinaryPinned': True, 'instance': 'accept', 'staged': staged}


def seal_row(item, wanted):
    """S6 seal rule for one absent-before path that now exists (None when absent)."""
    if item == fixture.AGENT_SOCKETS:
        # Only the fixture may create and mark this path. Never adopt a late directory.
        return None
    if item.exists() and item.is_dir() and not item.is_symlink():
        tag = item / MARKER
        if tag.is_symlink():
            raise ValueError('Owned directory marker became symlink')
        if tag.exists() and json.loads(tag.read_text()) != wanted:
            raise ValueError('Foreign marker')
        if not tag.exists():
            tag.write_text(json.dumps(wanted))
        return {'path': str(item), 'kind': 'directory'}
    if item.is_symlink():
        if item.parent.name not in ('sockets.target.wants', 'default.target.wants') or not str(item.resolve()).startswith(str(UNIT) + '/devbox-accept'):
            raise ValueError('Unexpected accept symlink; retain')
        return {'path': str(item), 'kind': 'symlink', 'target': os.readlink(item)}
    if item.exists() and item.is_file():
        if item.parent == UNIT and not item.read_bytes().startswith(SETUP_MARKER):
            raise ValueError('Unmanaged accept unit file')
        return {'path': str(item), 'kind': 'file', 'sha256': hashlib.sha256(item.read_bytes()).hexdigest()}
    if item.exists() and item.is_socket():
        return {'path': str(item), 'kind': 'socket'}
    return None


def seal(path, m):
    """Mark every accept root the installer/setup created (all proved absent before this run)."""
    try:
        view_fixture.seal_runtime(path, m, MARKER, fixture.HOME / '.config/devbox-accept')
    except ValueError:
        fixture.validate_plan(m)
        view_fixture.seal_interrupted_units(path, m, MARKER, UNIT, SETUP_MARKER, accept_paths())
        raise
    wanted = {'token': m['token'], 'sourceSha': m['sourceSha']}
    created = [row for row in (seal_row(Path(raw), wanted) for raw in m['absentBefore']) if row]
    m['sealedPaths'] = created
    dump(path, m)
    return {'status': 'PASS', 'sealedPaths': created}


def setup_managed(item):
    item = Path(item)
    return (item.parent == UNIT and item.name in SETUP_UNITS) or (
        item.name == 'paths.conf' and item.parent.name in SETUP_DROPINS and item.parent.parent == UNIT)


def reseal(path, m):
    """Upgrade flows (§11): only setup-managed unit files may change. New paths follow seal()."""
    view_fixture.seal_runtime(path, m, MARKER, fixture.HOME / '.config/devbox-accept')
    wanted = {'token': m['token'], 'sourceSha': m['sourceSha']}
    sealed = {row['path']: row for row in m.get('sealedPaths', [])}
    rows, changes = [], []
    for raw in m['absentBefore']:
        item = Path(raw)
        row = sealed.get(raw)
        if row is None:
            new = seal_row(item, wanted)
            if new:
                rows.append(new)
                changes.append({'path': raw, 'kind': new['kind'], 'oldSha256': None, 'newSha256': new.get('sha256'), 'new': True})
            continue
        if row['kind'] == 'directory':
            tag = item / MARKER
            if item.is_symlink() or not item.is_dir() or tag.is_symlink() or not tag.is_file() or json.loads(tag.read_text()) != wanted:
                raise ValueError('Sealed directory or its marker changed; retain: ' + raw)
        elif row['kind'] == 'file':
            if item.is_symlink() or not item.is_file():
                raise ValueError('Sealed file replaced; retain: ' + raw)
            data = item.read_bytes()
            digest = hashlib.sha256(data).hexdigest()
            if digest != row['sha256']:
                if not data.startswith(SETUP_MARKER) or not setup_managed(item):
                    raise ValueError('Changed sealed file is not a setup-managed unit; retain: ' + raw)
                changes.append({'path': raw, 'oldSha256': row['sha256'], 'newSha256': digest})
                row = {**row, 'sha256': digest}
        elif row['kind'] == 'symlink':
            if not item.is_symlink() or os.readlink(item) != row['target']:
                raise ValueError('Sealed link changed; retain: ' + raw)
        elif row['kind'] == 'socket':
            if (item.exists() or item.is_symlink()) and (item.is_symlink() or not item.is_socket()):
                raise ValueError('Sealed socket replaced; retain: ' + raw)
        rows.append(row)
    m['sealedPaths'] = rows
    m.setdefault('resealed', []).extend(changes)
    dump(path, m)
    return {'status': 'PASS', 'resealed': changes, 'sealedPaths': rows}


def proc_start(pid):
    return (Path('/proc') / str(pid) / 'stat').read_text().rsplit(')', 1)[1].split()[19]


def stop_mcp(rows, kill=os.kill, start=proc_start, sleep=time.sleep):
    """SIGTERM, then SIGKILL after 2 s, only for a recorded MCP pid whose start time still matches."""
    done = []
    for row in rows:
        try:
            if start(row['pid']) != row['start']:
                done.append({'pid': row['pid'], 'state': 'gone-or-reused'})
                continue
        except (FileNotFoundError, ProcessLookupError, IndexError):
            done.append({'pid': row['pid'], 'state': 'gone'})
            continue
        kill(row['pid'], signal.SIGTERM)
        sleep(2)
        try:
            if start(row['pid']) == row['start']:
                kill(row['pid'], signal.SIGKILL)
                done.append({'pid': row['pid'], 'state': 'killed'})
                continue
        except (FileNotFoundError, ProcessLookupError, IndexError):
            pass
        done.append({'pid': row['pid'], 'state': 'terminated'})
    return done


def end_product_objects(path, m, call=None):
    """Cleanup steps 2-4 (changes §11): owned tasks through the product, then runs, then terminals."""
    call = call or (lambda method, params: rpc_owned(path, method, params))
    steps = []
    for agent_id in list(m.get('agentIds', [])):
        try:
            task = call('agents.get', {'id': agent_id})
            if task.get('state') == 'closed':
                steps.append({'action': 'agent', 'id': agent_id, 'status': 'PASS', 'state': 'closed'})
                continue
            check = call('agents.discard_check', {'id': agent_id})
            call('agents.discard', {'id': agent_id, 'expect': discard_expect(check)})
            steps.append({'action': 'agent', 'id': agent_id, 'status': 'PASS', 'state': 'discarded'})
        except Exception as error:
            steps.append({'action': 'agent', 'id': agent_id, 'status': 'FAIL', 'error': str(error)[:300]})
    for run_id in list(m.get('runIds', [])):
        try:
            steps.append({'action': 'runtime.stop', 'runId': run_id, 'status': 'PASS', 'state': call('runtime.stop', {'runId': run_id}).get('state')})
        except Exception as error:
            # An exited run refuses a stop; the unit logic below proves what stays loaded.
            steps.append({'action': 'runtime.stop', 'runId': run_id, 'status': 'PASS', 'note': str(error)[:300]})
    for terminal_id in list(m.get('terminalIds', [])):
        try:
            call('terminal.close', {'id': terminal_id})
            steps.append({'action': 'terminal.close', 'id': terminal_id, 'status': 'PASS'})
        except Exception as error:
            steps.append({'action': 'terminal.close', 'id': terminal_id, 'status': 'PASS', 'note': str(error)[:300]})
    return steps


def owned_worktrees(m, listing=None):
    """Recorded agent worktrees per project; anything else is preserved (changes §11)."""
    listing = listing or (lambda project: [line[9:] for line in command('git', '-C', str(project), 'worktree', 'list', '--porcelain').splitlines()
                                             if line.startswith('worktree ')])
    root = Path(m['fixtureRoot'])
    recorded = set(m.get('agentWorktrees', []))
    remove = []
    for name, raw in (m.get('projectPaths') or {}).items():
        project = Path(raw)
        if not (project / '.git').exists():
            continue
        for tree in listing(project):
            tree = Path(tree)
            if tree == project:
                continue
            if str(tree) not in recorded or tree.parent != root / (name + '-agents') or '..' in tree.parts:
                raise ValueError('Unexpected worktree; preserve: ' + str(tree))
            remove.append((project, tree))
    return remove


def remove_absent_parents(m):
    """M6: a parent the product may create, proven absent before the run, is removed only when it is empty now."""
    rows = []
    for raw in sorted(m.get('absentParentsBefore') or [], key=lambda r: (-len(Path(r).parts), r)):
        item = Path(raw)
        if not item.exists() and not item.is_symlink():
            rows.append({'path': raw, 'state': 'absent'})
        elif item.is_symlink() or not item.is_dir() or any(item.iterdir()):
            rows.append({'path': raw, 'state': 'retained', 'why': 'not an empty directory'})
        else:
            item.rmdir()
            rows.append({'path': raw, 'state': 'removed'})
    return rows


def cleanup(path, m, call=None, absent_ok=False):
    # M5/N1: verify on disk before any stop or removal. An absent root skips only its own resources.
    path, owned, root_state = owned_manifest(path, absent_ok)
    absent = root_state == 'absent'
    if any(owned.get(key) != m.get(key) for key in ('token', 'fixtureRoot', 'sourceSha')):
        raise ValueError('Cleanup was given a manifest that differs from the owned one on disk')
    apps = view_fixture.mcp_manifest(owned) or view_fixture.mcp_manifest(m)
    m = owned
    interrupted = apps and view_fixture.interrupted_setup(m)
    if set(m['absentBefore']) != {str(p) for p in accept_paths()}:
        raise ValueError('Cleanup allowlist mismatch')
    if not set(m.get('absentParentsBefore') or []) <= {str(p) for p in parent_candidates()}:
        raise ValueError('Recorded parent directory is not one the product creates; retain everything')
    proof = fixture.mcp_cleanup_proof(m) if apps and not absent and not interrupted else None
    profile = fixture.HOME / '.config/devbox-accept' if apps else None
    profile_proof = view_fixture.profile_receipts(m, MARKER, profile) if apps else None
    held = []
    mcp = stop_mcp(m.get('mcpProcesses', []))
    if absent:
        # Their processes still end below: the recorded run and agent units, the tmux unit and the daemon are stopped.
        product = [{'action': 'product', 'status': 'NOT_RUN', 'reason': 'fixture root absent'}]
    elif apps:
        # A synthetic chat in a non-Git folder has no changes or checkout
        # to discard. Its host is stopped by the recorded scope below.
        product = [{'action': 'product', 'status': 'NOT_RUN', 'reason': 'No MCP Apps checkout to discard'}]
    elif Path(m['socketPath']).is_socket():
        product = end_product_objects(path, m, call)
    else:
        product = [{'action': 'product', 'status': 'NOT_RUN', 'reason': 'socket absent'}]
    dump(path.parent / 'cleanup-product-steps.json', {'mcp': mcp, 'product': product})
    journal = subprocess.run(['journalctl', '--user', '-u', 'devbox-accept@accept.service', '-n', '300', '--no-pager', '-o', 'short-monotonic'],
                             capture_output=True, text=True, timeout=20, env=systemd_env())
    dump(path.parent / 'owned-daemon-journal.json', {'exit': journal.returncode, 'stdout': journal.stdout[-200000:],
                                                     'stderr': redact_text(journal.stderr, 4000)})
    units = set(accept_runtime_units())
    if any(not u.endswith(('.service', '.scope')) for u in units):
        raise ValueError('Unknown owned runtime unit')
    allowed = set(INSTANCE_UNITS)
    if apps:
        known = view_fixture.mcp_scopes(m)
    else:
        known = {'devbox-accept-run-' + i + '.service' for i in m.get('runIds', [])}
        known |= {u for u in units if any(agent_scope_of(i, u) for i in m.get('agentIds', []))}
    if not units <= known:
        raise ValueError('Unrecorded accept jobs; preserve until ownership reviewed')
    sealed = {row['path']: row for row in m.get('sealedPaths', [])}
    for unit in sorted(units | allowed):
        state = unit_state(unit)
        if state['LoadState'] == 'not-found':
            continue
        if unit in allowed:
            check_fragment(state, sealed, unit, interrupted)
        run_checked(['systemctl', '--user', 'stop', unit], timeout=20, env=systemd_env())
    for unit in sorted(units | allowed):
        if unit_state(unit)['ActiveState'] not in ('inactive', 'failed'):
            raise ValueError('Owned unit still active')
    # A failed transient run/agent unit stays loaded until reset-failed (the product's runtime.stop does the
    # same). Only units recorded in this manifest (units <= known above) are reset; nothing else is touched.
    for unit in sorted(units):
        if unit_state(unit)['ActiveState'] == 'failed':
            run_checked(['systemctl', '--user', 'reset-failed', unit], timeout=20, env=systemd_env())
    root = Path(m['fixtureRoot'])
    for project, tree in ([] if absent or apps else owned_worktrees(m)):
        run_checked(['git', '-C', str(project), 'worktree', 'remove', '--force', str(tree)], timeout=30,
                    env={'GIT_CONFIG_GLOBAL': '/dev/null', 'GIT_CONFIG_NOSYSTEM': '1', 'PATH': '/usr/bin:/bin'})
    for row in ([] if apps else reversed(m.get('createdFiles', []))):
        item = Path(row['path'])
        if item.is_relative_to(root):
            continue
        if item.exists() and item.is_file() and not item.is_symlink() and hashlib.sha256(item.read_bytes()).hexdigest() == row['sha256']:
            item.unlink()
    for raw in reversed(m['absentBefore']):
        item = Path(raw)
        if not item.exists() and not item.is_symlink():
            continue
        if item == fixture.AGENT_SOCKETS:
            fixture.remove_agent_sockets(m)
            continue
        row = sealed.get(raw)
        if interrupted and (not row or row.get('kind') != 'file' or 'setupIdentity' not in row):
            held.append(raw)
            continue
        if item == profile:
            if not row or row['kind'] != 'directory' or not view_fixture.remove_profiles(m, MARKER, item, profile_proof, path):
                held.append(raw)
            continue
        if row is None:
            if item.is_dir() and not item.is_symlink() and not any(item.iterdir()):
                item.rmdir()
                continue
            raise ValueError('Unsealed accept resource retained: ' + raw)
        if row['kind'] == 'directory':
            if item.is_symlink():
                raise ValueError('Owned directory replaced')
            if json.loads((item / MARKER).read_text()) != {'token': m['token'], 'sourceSha': m['sourceSha']}:
                raise ValueError('Marker changed')
            shutil.rmtree(item)
        elif row['kind'] == 'symlink':
            if not item.is_symlink() or os.readlink(item) != row['target']:
                raise ValueError('Owned link changed')
            item.unlink()
        elif row['kind'] == 'file':
            if not sealed_file(item, row, interrupted):
                raise ValueError('Owned file changed')
            item.unlink()
        elif row['kind'] == 'socket':
            if not item.is_socket() or item.is_symlink():
                raise ValueError('Owned socket changed')
            item.unlink()
    run_checked(['systemctl', '--user', 'daemon-reload'], timeout=20, env=systemd_env())
    parents = remove_absent_parents(m)
    retained = apps and not absent
    if absent:
        if owned_manifest(path, True)[2] != 'absent':  # N1: a root that appeared since the first check is retained
            raise ValueError('Owned fixture root appeared during cleanup; retain: ' + str(root))
    elif apps:
        if proof is not None and not held:
            try:
                _, final = load_owned(path)
                fixture.validate_plan(final)
                if final != m:
                    raise ValueError('Changed MCP Apps ownership')
                view_fixture.remove_mcp_root(final, MARKER, proof)
                retained = False
            except view_fixture.UNCERTAIN:
                pass  # Never record foreign file names, contents or command output.
    else:
        load_owned(path)  # M5: checked again right before the root goes
        shutil.rmtree(root)
    remaining = [str(p) for p in accept_paths() if p.exists() or p.is_symlink()]
    deadline = time.monotonic() + 10
    loaded = accept_runtime_units()
    while loaded and time.monotonic() < deadline:
        time.sleep(0.5)
        loaded = accept_runtime_units()
    if set(remaining) - set(held) or loaded:
        raise ValueError('Accept resources remain after cleanup: ' + repr(remaining + loaded))
    failed = [s for s in product if s.get('status') == 'FAIL']
    note = {'fixtureRoot': 'absent'} if absent else {}
    if retained:
        held.insert(0, str(root))
        note['fixtureRoot'] = 'retained'
    if held:
        note.update(retainedResources=held, reason='MCP Apps fixture changed or ownership incomplete')
    result = {'status': 'FAIL' if held else 'PASS', 'productFailures': failed, **note}
    dump(path.parent / 'fixture-cleanup.json', {**result, 'units': sorted(units | allowed), 'root': str(root), 'parents': parents})
    return result


def sealed_file(item, row, interrupted, unit=None):
    if interrupted:
        return view_fixture.setup_matches(item, row, UNIT, SETUP_MARKER, unit)
    return row and row.get('kind') == 'file' and not item.is_symlink() and hashlib.sha256(item.read_bytes()).hexdigest() == row['sha256']


def check_fragment(state, sealed, unit, interrupted=False):
    template = Path(state.get('FragmentPath', ''))
    row = sealed.get(str(template))
    if not sealed_file(template, row, interrupted, unit):
        raise ValueError('Unit file ownership changed; will not stop it: ' + unit)


def restart_tmux(m, case, state=unit_state, run=subprocess.run):
    """K1 추가(tmux 업그레이드) only, with Q3: restart the owned tmux unit after the fragment hash check."""
    if case != 'K1X-TMUXUP' or m.get('flow') != 'wsl-fresh' or (m.get('answers') or {}).get('Q3') is not True:
        raise ValueError('The owned tmux unit restarts only in K1X-TMUXUP with Q3 yes')
    current = state(TMUX_UNIT)
    check_fragment(current, {row['path']: row for row in m.get('sealedPaths', [])}, TMUX_UNIT)
    run_checked(['systemctl', '--user', 'restart', TMUX_UNIT], timeout=20, run=run, env=systemd_env())
    return {'status': 'PASS', 'unit': TMUX_UNIT, 'before': {k: current.get(k) for k in ('ActiveState', 'MainPID', 'InvocationID')}}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('action', choices=['fingerprint', 'instance', 'seal', 'reseal', 'cleanup', 'rpc', 'restart-tmux'])
    parser.add_argument('--ownership')
    parser.add_argument('--method')
    parser.add_argument('--params', default='{}')
    parser.add_argument('--case')
    args = parser.parse_args()
    if args.action == 'fingerprint':
        print(json.dumps(fingerprint()))
        return
    require_lock()
    # N1 (Ruling 88): only RECOVERY accepts a fixture root that lstat proves absent; cleanup reports it itself.
    path, m, root = owned_manifest(args.ownership, args.action in RECOVERY)
    note = {'fixtureRoot': 'absent'} if root == 'absent' else {}
    if args.action == 'rpc':
        print(json.dumps(rpc_owned(path, args.method, json.loads(args.params))))
        return
    actions = {'instance': lambda: instance_proof(m), 'seal': lambda: {**seal(path, m), **note}, 'reseal': lambda: {**reseal(path, m), **note},
               'cleanup': lambda: cleanup(path, m, absent_ok=True), 'restart-tmux': lambda: restart_tmux(m, args.case)}
    result = actions[args.action]()
    print(json.dumps(result))
    if args.action == 'cleanup' and result.get('status') == 'FAIL':
        raise SystemExit(1)


if __name__ == '__main__':
    main()
