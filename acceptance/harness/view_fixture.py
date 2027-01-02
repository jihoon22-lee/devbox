"""Private, fixed inputs for the three installed views."""
from contextlib import ExitStack
import hashlib
import json
import os
import re
import stat
import tempfile
from pathlib import Path

from common import MANIFEST_LOCK, SHA_RE, dump, git

VIEWS = ('chatView', 'noteView', 'runView')
# Only the synthetic protocol. No interpreter for commands, templates or incoming text.
# The daemon requires a direct tool command. Keep isolation and no bytecode in the shebang.
TOOL = '''#!/usr/bin/python3 -IB
import json, sys
from pathlib import Path
root = Path(__file__).parent
sys.path.insert(0, str(root))
from words import respond
script = json.loads((root / 'script.json').read_text())
for line in sys.stdin:
    for reply in respond(json.loads(line), script, root):
        print(json.dumps(reply), flush=True)
'''
WORDS = '''def event(kind, **value):
    return {'event': {'type': kind, 'value': value}}


def respond(message, script, root):
    if 'probe' in message:
        yield {'probed': script['probe']}
    elif 'open' in message:
        opened = message['open']
        conversation = (opened.get('conversation') or {}).get('id') or opened['fresh']
        yield event('opened', conversation=conversation, version='1.0.0', replaced=False)
        yield event('reported', model='synthetic')
    elif 'close' in message:
        raise SystemExit
    elif 'command' in message:
        cmd = message['command']
        turn, request = 's7-turn', 's7-request'
        folder = str(root / 'P-TOOLS')
        if cmd['type'] in ('instruct', 'steer'):
            with (root / 'sent').open('ab') as log:
                log.write(b'I')
            if cmd['type'] != 'instruct' or cmd['content'].get('text') != script['instruction']:
                raise ValueError('Unexpected instruction')
            yield event('accepted', instruction=cmd['id'])
            yield event('turnStarted', turn=turn, by='user', quiet=False)
            ask = dict(type='permission', action='command', subject=script['subject'], folder=folder, files=[])
            yield event('item', key=request, turn=turn, open=True,
                        body=dict(kind='request', id=request, ask=ask, answers=['allowOnce', 'refuse'],
                                  complete=True, state=dict(type='open')))
        elif cmd['type'] == 'answer' and cmd['request'] == request and cmd['answer'].get('choice') == 'refuse':
            with (root / 'sent').open('ab') as log:
                log.write(b'R')
            yield event('requestClosed', request=request)
            for i, text in enumerate(script['rows']):
                yield event('item', key='s7-row-' + str(i), turn=turn, open=False,
                            body=dict(kind='answer', text=text, questions=[]))
            yield event('turnEnded', turn=turn, end=dict(type='completed'))
        else:
            raise ValueError('Unexpected synthetic command')
'''
SCRIPT = json.dumps(dict(instruction='s7-instruction', subject='s7-never-run',
                         rows=['s7-answer-%02d\n\n' % i + '\n'.join('- fixed line %02d' % j for j in range(12)) for i in range(6)],
                         probe=dict(type='ready', version='1.0.0', models=[dict(value='synthetic', label='synthetic',
                                    efforts=[], isDefault=True)], support=[['approval','yes'], ['resume','yes']])))
TABLE = dict(version=1, id='check', fields=[dict(key='due', type='date', name='Due')],
             views=[dict(id='all', name='전체', type='table', columns=['due'], filters=[], sort=[])])


def files(case):
    if case in ('chatView', 'MCPAPP'):
        return {'synthetic': TOOL, 'words.py': WORDS, 'script.json': SCRIPT}
    if case == 'noteView':
        return {'s7-table.md': '# s7\n\n~~~devbox-db\n' + json.dumps(TABLE) + '\n~~~\n\ns7-body\n',
                's7-row.md': '---\ntitle: s7-row\ndevbox-row: check/s7\ndue: 2026-12-26\n---\ns7\n'}
    return {}


def pins(root, vault, case):
    folder = Path(vault if case == 'noteView' else root)
    return {name: dict(path=str(folder / name), sha256=hashlib.sha256(text.encode()).hexdigest(),
                       mode=0o700 if name == 'synthetic' else 0o600)
            for name, text in files(case).items()}


def chat_profile(root):
    return dict(id='s7-chat', label='s7 chat', hooks='synthetic', command=f'{root}/synthetic --fixed')


def run_definitions(m):
    # Save only. No confirmation of schedule use and no runtime.start for this ID.
    owner = dict(kind='personal')
    return [dict(owner=owner, saveTo='thisPc', **{'def': row}) for row in (
        dict(kind='task', id='s7-same', command='true', cwd=m['projectPaths']['P-TOOLS'], dependsOn=[],
             env={}, target='linux', worktree=None, secrets=[]),
        dict(kind='schedule', id='s7-skip', task='s7-same', cron='0 9 15 6 *', tz=None, missed='skip'))]


# Unlike performance cases, this run uses an uninstrumented native window.
# The helper approval pins the hash. Never infer it from an unreviewed tree.
MCP_SOURCE = 'crates/api/tests/support/mcp_window.py'
MCP_SOURCE_BYTES = 32768
MCP_SHA256 = 'be891c61a02148baf1f93050d40bca60e8be4c4b1412dc538a22c92e169e3608'
MCP_MARKER = 'mcp-confirmed-once'


def mcp_pin(root):
    return dict(path=str(Path(root) / 'P-TOOLS' / 'mcp_window.py'), mode=0o600, sha256=MCP_SHA256)


def _regular(path, limit, mode=None):
    """A bounded read from the verified file, never a link or FIFO."""
    if not stat.S_ISREG(path.lstat().st_mode) or path.resolve(strict=True) != path:
        raise ValueError('Unexpected MCP Apps path')
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    with os.fdopen(fd, 'rb') as stream:
        st = os.fstat(fd)
        if (not stat.S_ISREG(st.st_mode) or st.st_uid != os.getuid() or st.st_nlink != 1
                or mode is not None and stat.S_IMODE(st.st_mode) != mode
                or st.st_size > limit or not os.path.samestat(st, path.lstat())):
            raise ValueError('Unexpected MCP Apps file')
        data = stream.read(limit + 1)
        if len(data) != st.st_size:
            raise ValueError('MCP Apps file changed during read')
        return data, [st.st_dev, st.st_ino, st.st_ctime_ns]


def read_mcp_manifest(path):
    """The original regular file only. A replacement link is never a recovery source."""
    data, _ = _regular(Path(path), 4 * 1024 * 1024)
    return json.loads(data)


def manifest_text(value):
    # JSON equality must distinguish e.g. generation 1 from true and 1.0.
    return json.dumps(value, sort_keys=True, allow_nan=False)


class McpStage:
    """Remember only records written by this run, starting with its first private claim."""

    def __init__(self, evidence, manifest):
        self.path = evidence / ('ownership-' + manifest['token'] + '.json')
        self.expected = self._snapshot(manifest)
        self.lost = False

    @staticmethod
    def _snapshot(m):
        return manifest_text(m)

    def written(self, path, manifest):
        # The writer's own object is authoritative, even on a partial setup.
        self.expected = self._snapshot(manifest)
        self.read(path)

    def update(self, path, change):
        self.written(path, update_mcp_manifest(path, self.read(path), change))

    def read(self, path):
        try:
            if not self.lost and Path(path) == self.path:
                m = read_mcp_manifest(self.path)
                if self._snapshot(m) == self.expected:
                    return m
        except Exception:
            pass
        self.lost = True
        raise ValueError('Changed MCP Apps ownership')


def update_mcp_manifest(path, before, change):
    """A daemon reply cannot restore or replace an ownership record lost during the call."""
    path = Path(path)
    with MANIFEST_LOCK:
        old = manifest_text(before)
        current = read_mcp_manifest(path)
        if manifest_text(current) != old:
            raise ValueError('Changed MCP Apps ownership')
        change(current)
        if manifest_text(current) == old:
            return current
        # Keep the shared dump() format, without following an existing .tmp entry.
        with tempfile.NamedTemporaryFile(mode='w', encoding='utf-8', dir=path.parent, delete=False) as file:
            temp = Path(file.name)
            try:
                json.dump(current, file, ensure_ascii=False, indent=2)
                file.write('\n')
                file.flush()
                if manifest_text(read_mcp_manifest(path)) != old:
                    raise ValueError('Changed MCP Apps ownership')
                temp.replace(path)
            finally:
                temp.unlink(missing_ok=True)
        return current


def mcp_source(worktree, sha):
    if worktree is None or not SHA_RE.fullmatch(sha):
        raise ValueError('MCP Apps requires the bound candidate')
    data, _ = _regular(Path(worktree).resolve(strict=True) / MCP_SOURCE, MCP_SOURCE_BYTES)
    if hashlib.sha256(data).hexdigest() != MCP_SHA256 or git(worktree, 'show', sha + ':' + MCP_SOURCE) != data:
        raise ValueError('Unreviewed MCP Apps source')
    return data.decode('utf-8')


def mcp_inputs(m, owner_marker):
    """Pin private directory identities as well as all executable input bytes."""
    root = Path(m['fixtureRoot'])
    project = root / 'P-TOOLS'
    vault = Path(m['vaultPath'])
    pins = {**m['viewFiles'], 'mcp_window.py': m['mcpWindowFile']}
    ids = {}
    for directory in (root, project, vault):
        st = directory.lstat()
        if (directory.resolve(strict=True) != directory or not stat.S_ISDIR(st.st_mode)
                or stat.S_IMODE(st.st_mode) != 0o700 or st.st_uid != os.getuid()):
            raise ValueError('Changed MCP Apps directory')
        ids[directory.name] = [st.st_dev, st.st_ino]
    root_files = {owner_marker, 'P-TOOLS', Path(m['vaultPath']).name, *m['viewFiles']}
    if ({p.name for p in root.iterdir()} - {'sent'} != root_files or
            {p.name for p in project.iterdir()} - {MCP_MARKER} != {'mcp_window.py'} or
            {p.name for p in vault.iterdir()} != {m['markerPath']}):
        raise ValueError('Unexpected MCP Apps fixture entries')
    owner, ids[owner_marker] = _regular(root / owner_marker, 1024)
    note, ids[m['markerPath']] = _regular(vault / m['markerPath'], 1024, 0o600)
    if (owner != json.dumps({'token': m['token'], 'sourceSha': m['sourceSha']}).encode()
            or note != m['markerText'].encode()):
        raise ValueError('Changed MCP Apps marker')
    for name, pin in pins.items():
        limit = MCP_SOURCE_BYTES if name == 'mcp_window.py' else 16384
        data, ids[name] = _regular(Path(pin['path']), limit, pin['mode'])
        if hashlib.sha256(data).hexdigest() != pin['sha256']:
            raise ValueError('Changed MCP Apps fixture input')
    return ids


def mcp_outputs(m, identities=None):
    """Return only verified presence flags, never file contents."""
    root = Path(m['fixtureRoot'])
    def present(path, expected):
        try:
            path.lstat()
        except FileNotFoundError:
            return False
        data, identity = _regular(path, len(expected))
        if identities is not None:
            identities[path.name] = identity
        if data != expected:
            raise ValueError('Unexpected MCP Apps receipt')
        return True
    return present(root / 'P-TOOLS' / MCP_MARKER, b'17'), present(root / 'sent', b'I')


def mcp_manifest(m):
    """A damaged MCP manifest must never fall through to general Git cleanup."""
    return (any(key in m for key in ('mcpApps', 'mcpCases', 'mcpInputIdentity', 'mcpWindowFile',
                                     'mcpProfileIdentity', 'mcpRuntimeIdentity', 'mcpRuntimeSealed', 'mcpInterruptedSetup'))
            or ('viewFiles' in m and isinstance(m.get('projectPaths'), dict) and set(m['projectPaths']) == {'P-TOOLS'}))


def mcp_scopes(m):
    """Only the one host observed by record_chat, never a legacy or subsequent launch."""
    ids = m.get('agentIds')
    if (m.get('mcpApps') is True and isinstance(ids, list) and len(ids) == 1 and isinstance(ids[0], str)
            and re.fullmatch('a[0-9a-f]{32}', ids[0]) and type(m.get('chatGeneration')) is int
            and m['chatGeneration'] == 1):
        return {'devbox-accept-agent-' + ids[0] + '-1.scope'}
    return set()


def mcp_receipts(m, marker):
    """The approved immutable inputs and any exact receipts present at teardown."""
    identities = mcp_inputs(m, marker)
    if (m.get('mcpApps') is not True or m.get('fixtureRootAbsentBefore') is not True
            or identities != m.get('mcpInputIdentity') or m.get('agentWorktrees')):
        raise ValueError('Incomplete MCP Apps ownership')
    confirmed, sent = mcp_outputs(m, identities)
    if sent and (not confirmed or not isinstance(m['agentIds'], list) or len(m['agentIds']) != 1
                 or not re.fullmatch('a[0-9a-f]{32}', m['agentIds'][0])
                 or type(m.get('chatGeneration')) is not int or m['chatGeneration'] != 1):
        raise ValueError('Unbound MCP Apps instruction')
    return identities


# A failed check can leave separately proven resources eligible for cleanup.
UNCERTAIN = (OSError, ValueError, KeyError, TypeError, RuntimeError, AttributeError, OverflowError)


def _directory(close, expected, name, parent=None):
    fd = os.open(name, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW, dir_fd=parent)
    close.callback(os.close, fd)
    if parent is not None:
        st = os.fstat(fd)
        if [st.st_dev, st.st_ino] != expected[name]:
            raise ValueError('Replaced MCP Apps directory')
    return fd


def _remove(fd, name, expected, *, empty=False):
    st = os.stat(name, dir_fd=fd, follow_symlinks=False)
    identity = [st.st_dev, st.st_ino]
    if not empty:
        identity.append(st.st_ctime_ns)
    if identity != expected[name]:
        raise ValueError('Replaced MCP Apps entry')
    if empty:
        os.rmdir(name, dir_fd=fd)
    else:
        os.unlink(name, dir_fd=fd)


def _finish(base, folder, name, marker, expected):
    if os.listdir(folder) != [marker]:
        raise ValueError('Unexpected MCP Apps entry at removal')
    _remove(folder, marker, expected)
    _remove(base, name, expected, empty=True)


def remove_mcp_root(m, marker, expected):
    """Revalidate after stopping the host. Unlink only reviewed leaves, never a recursive tree."""
    root = Path(m['fixtureRoot'])
    vault = Path(m['vaultPath']).name
    with ExitStack() as close:
        base = _directory(close, expected, root.parent)
        folder = _directory(close, expected, root.name, base)
        project = _directory(close, expected, 'P-TOOLS', folder)
        notes = _directory(close, expected, vault, folder)
        if mcp_receipts(m, marker) != expected:
            raise ValueError('MCP Apps fixture changed during cleanup')

        # Parent handles prevent a moved project or vault from redirecting
        # the operation. rmdir refuses late additions, including hidden files.
        if MCP_MARKER in expected:
            _remove(project, MCP_MARKER, expected)
        _remove(project, 'mcp_window.py', expected)
        _remove(folder, 'P-TOOLS', expected, empty=True)
        _remove(notes, m['markerPath'], expected)
        _remove(folder, vault, expected, empty=True)
        if 'sent' in expected:
            _remove(folder, 'sent', expected)
        for name in m['viewFiles']:
            _remove(folder, name, expected)
        _finish(base, folder, root.name, marker, expected)


def profile_inputs(m, marker, folder):
    """The exact private TOML, its owner marker and the folder that was staged."""
    st = folder.lstat()
    if (m.get('mcpApps') is not True or not stat.S_ISDIR(st.st_mode) or st.st_uid != os.getuid()
            or stat.S_IMODE(st.st_mode) != 0o700 or folder.resolve(strict=True) != folder):
        raise ValueError('Unexpected MCP Apps configuration directory')
    ids = {folder.name: [st.st_dev, st.st_ino]}
    owner, ids[marker] = _regular(folder / marker, 1024)
    if owner != json.dumps({'token':m['token'], 'sourceSha':m['sourceSha']}).encode():
        raise ValueError('Changed MCP Apps configuration owner')
    for name, key in [('config.toml', 'config'), ('config.local.toml', 'configLocal')]:
        data, ids[name] = _regular(folder / name, 16384, 0o600)
        if m[key+'Path'] != str(folder / name) or data != m[key+'Text'].encode():
            raise ValueError('Changed MCP Apps profile')
    if {p.name for p in folder.iterdir()} - {'accept'} != {marker, 'config.toml', 'config.local.toml'}:
        raise ValueError('Unexpected MCP Apps configuration entry')
    return ids


def _runtime_entries(runtime):
    """Inspect the setup directory by handle. Never open env or tmux.conf."""
    st = os.fstat(runtime)
    if not stat.S_ISDIR(st.st_mode) or st.st_uid != os.getuid():
        raise ValueError('Changed MCP Apps runtime directory')
    ids = {'accept': [st.st_dev, st.st_ino, st.st_ctime_ns]}
    for name in os.listdir(runtime):
        entry = os.stat(name, dir_fd=runtime, follow_symlinks=False)
        if (name not in ('env', 'tmux.conf') or not stat.S_ISREG(entry.st_mode)
                or entry.st_uid != os.getuid() or entry.st_nlink != 1):
            raise ValueError('Unexpected MCP Apps runtime entry')
        ids[name] = [entry.st_dev, entry.st_ino, entry.st_ctime_ns]
    if os.fstat(runtime).st_ctime_ns != st.st_ctime_ns:
        raise ValueError('MCP Apps runtime changed during inspection')
    return ids


def _runtime_identity(m, marker, folder):
    ids = profile_inputs(m, marker, folder)
    if ids != m.get('mcpProfileIdentity'):
        raise ValueError('Changed MCP Apps profile identity')
    with ExitStack() as close:
        base = _directory(close, ids, folder.parent)
        config = _directory(close, ids, folder.name, base)
        try:
            runtime = os.open('accept', os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW, dir_fd=config)
        except FileNotFoundError:
            return ids, {}
        close.callback(os.close, runtime)
        return ids, _runtime_entries(runtime)


def verify_runtime(m, marker, folder):
    """Expose the instance's setup identities, never its environment or tmux contents."""
    _, current = _runtime_identity(m, marker, folder)
    if interrupted_setup(m) or not _staged_only(m) and not _same_runtime(m, current):
        raise ValueError('Changed MCP Apps runtime identity')
    return current


def _setup_proven(path, m, current):
    """The fallback seal in teardown may run even if setup never started."""
    proof_path = path.parent / 'instance-proof-candidate.json'
    try:
        proof_path.lstat()
    except FileNotFoundError:
        return not current
    evidence, _ = _regular(proof_path, 262144)
    proof = json.loads(evidence)
    artifact = m['linuxArtifacts']['candidate']
    return (proof['staged']['vaultPath'] == m['vaultPath'] and proof['staged']['mcpRuntimeIdentity'] == current
            and proof['status'] == 'PASS' and proof['instance'] == 'accept' and proof['runningBinaryPinned'] is True
            and proof['phase'] == m['phase'] == 'candidate' and proof['binarySha256'] == artifact['sha256']
            and proof['sourceSha'] == m['sourceSha'] == m['phaseSha'] == artifact['source_sha']
            and proof['version'] == m['phaseVersion'] == artifact['version'])


def _staged_only(m):
    return m['mcpRuntimeIdentity'] is None and 'mcpRuntimeSealed' not in m


def interrupted_setup(m):
    return 'mcpInterruptedSetup' in m or any('setupIdentity' in row for row in m.get('sealedPaths', []))


def _same_runtime(m, current):
    if _staged_only(m):
        return not current
    recorded = m['mcpRuntimeIdentity']
    return (m.get('mcpRuntimeSealed') is True and current == recorded
            and all(type(part) is int for identity in recorded.values() for part in identity))


def seal_runtime(path, m, marker, folder):
    """Stage records None. The first seal fixes even an empty set before other seal steps may fail."""
    if not mcp_manifest(m):
        return
    try:
        path = Path(path)
        if path.resolve(strict=True) != path or json.loads(path.read_text()) != m:
            raise ValueError('Stale MCP Apps manifest')
        current = verify_runtime(m, marker, folder)
        if _staged_only(m):
            if not _setup_proven(path, m, current):
                raise ValueError('Missing MCP Apps setup proof')
            m.update(mcpRuntimeIdentity=current, mcpRuntimeSealed=True)
            dump(path, m)
    except UNCERTAIN:
        raise ValueError('Cannot seal MCP Apps runtime; retain the configuration') from None


# Pinned bytes of setup::render_units(Accept). A managed prefix alone cannot identify a template.
_SETUP = {
    'devbox-accept@.socket': (
        b'[Unit]\nDescription=devbox daemon socket (%i)\n\n[Socket]\nListenStream=%t/devbox-%i.sock\n'
        b'SocketMode=0600\n\n[Install]\nWantedBy=sockets.target\n'),
    'devbox-accept@.service': (
        b'[Unit]\nDescription=devbox daemon (%i)\nRequires=devbox-accept@%i.socket\nAfter=devbox-accept@%i.socket\n\n'
        b'[Service]\nType=notify\nTimeoutStartSec=15min\nEnvironmentFile=-%h/.config/devbox-accept/%i/env\n'
        b'Environment=DEVBOX_INSTANCE=%i\nExecStart=%h/.local/share/devbox-accept/bin/devbox daemon\n'
        b'Restart=on-failure\nRestartSec=1\nKillMode=mixed\n\n[Install]\nWantedBy=default.target\n'),
    'devbox-accept-tmux@.service': (
        b'[Unit]\nDescription=devbox tmux server (%i)\n\n[Service]\nType=exec\n'
        b'EnvironmentFile=-%h/.config/devbox-accept/%i/env\nUnsetEnvironment=TMUX TMUX_TMPDIR\n'
        b'ExecStart=/usr/bin/env tmux -D -L devbox-%i -f %h/.config/devbox-accept/%i/tmux.conf\n'
        b'ExecStop=/usr/bin/env tmux -L devbox-%i kill-server\nKillMode=control-group\n\n[Install]\nWantedBy=default.target\n'),
}


def _unit_record(template, setup_marker):
    data, identity = _regular(template, 4096, 0o600)
    if data != setup_marker + _SETUP[template.name]:
        raise ValueError('Changed accept unit template')
    return dict(path=str(template), kind='file', setupIdentity=identity, sha256=hashlib.sha256(data).hexdigest())


def setup_matches(template, row, unit_dir, setup_marker, unit):
    """Recheck the exact file before stopping the instance and again before unlinking."""
    try:
        return (template.parent == unit_dir and template.name in _SETUP
                and (unit is None or unit == template.name.replace('@.', '@accept.'))
                and row == _unit_record(template, setup_marker))
    except UNCERTAIN:
        return False


def seal_interrupted_units(path, m, marker, unit_dir, setup_marker, allowed):
    """Setup can publish units before the daemon proves the instance. Keep everything else unclaimed."""
    path = Path(path)
    try:
        if (not _staged_only(m) or interrupted_setup(m) or path.resolve(strict=True) != path
                or json.loads(path.read_text()) != m
                or m['agentIds'] or m['projectIds'] or path.name != 'ownership-' + m['token'] + '.json'
                or m['sourceSha'] != m['linuxArtifacts']['candidate']['source_sha']):
            return
        try:
            (path.parent / 'instance-proof-candidate.json').lstat()
        except FileNotFoundError:
            pass
        else:
            return  # A failed comparison against an existing instance is never a new setup.
        paths = {str(item) for item in allowed}
        config = unit_dir.parent.parent / 'devbox-accept'
        if (set(m['absentBefore']) != paths or set(m['wslPreflight']['absentPaths']) != paths
                or str(config) not in paths or mcp_inputs(m, marker) != m['mcpInputIdentity']
                or profile_inputs(m, marker, config) != m['mcpProfileIdentity']):
            return
        runtime = (config / 'accept').lstat()
        if not stat.S_ISDIR(runtime.st_mode) or runtime.st_uid != os.getuid():
            return
        existing = {row['path'] for row in m['sealedPaths']}
        rows = []
        for name in _SETUP:
            template = unit_dir / name
            if str(template) not in paths or str(template) in existing:
                continue
            try:
                rows.append(_unit_record(template, setup_marker))
            except UNCERTAIN:
                continue
        if rows and json.loads(path.read_text()) == m:
            m.update(mcpInterruptedSetup=True, sealedPaths=m['sealedPaths'] + rows)
            dump(path, m)
    except UNCERTAIN:
        return  # The caller still reports the failed runtime seal.


def profile_receipts(m, marker, folder):
    """Only the exact staged profile and the previously sealed setup entries may be removed."""
    try:
        ids, current = _runtime_identity(m, marker, folder)
        if not _same_runtime(m, current):
            return None
        if current:
            ids.update(current)
            # Removing its own leaves changes the directory ctime. At rmdir, match the opened inode.
            ids['accept'] = current['accept'][:2]
        return ids
    except UNCERTAIN:
        return None


def remove_profiles(m, marker, path, expected, ownership):
    if expected is None:
        return False
    try:
        with ExitStack() as close:
            base = _directory(close, expected, path.parent)
            folder = _directory(close, expected, path.name, base)
            if json.loads(ownership.read_text()) != m or profile_receipts(m, marker, path) != expected:
                return False
            if 'accept' in expected:
                runtime = _directory(close, expected, 'accept', folder)
                if _runtime_entries(runtime) != m['mcpRuntimeIdentity']:
                    return False
                for name in ('env', 'tmux.conf'):
                    if name in expected:
                        _remove(runtime, name, expected)
                _remove(folder, 'accept', expected, empty=True)
            for name in ('config.toml', 'config.local.toml'):
                _remove(folder, name, expected)
            _finish(base, folder, path.name, marker, expected)
        return True
    except UNCERTAIN:
        return False
