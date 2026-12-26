"""Private daemon, RPC and cleanup for conversation_use."""
from contextlib import closing
import json, os
from pathlib import Path
import re, shutil
import socket, sqlite3, struct
import subprocess as sp
import time, zlib

from common import process_start

REPO = Path(__file__).resolve().parents[2]
LIMIT = dict(codex=10, claude=10, opencode=8, antigravity=8, pi=8, omp=9)

def work_folder(root, tool):
    return root / tool / ('작업' if tool == 'claude' else 'work')

class Stop(Exception):
    pass

def require(ok, why):
    if not ok:
        raise Stop(why)

def until(check, delay=.15, timeout=150, why='timeout'):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        if result := check():
            return result
        time.sleep(delay)
    raise Stop(why)

def red_png():
    def chunk(tag, data):
        return struct.pack('>I', len(data)) + tag + data + struct.pack('>I', zlib.crc32(tag + data))
    header = struct.pack('>IIBBBBB', 64, 64, 8, 2, 0, 0, 0)
    raw = (b'\0' + b'\xff\0\0' * 64) * 64
    return b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', header) + chunk(b'IDAT', zlib.compress(raw)) + chunk(b'IEND', b'')

def systemctl(*args):
    return sp.check_output(['systemctl', '--user', *args], text=True, stdin=sp.DEVNULL,
                           timeout=20, stderr=sp.DEVNULL)

def units(name):
    listing = systemctl('list-units', '--all', '--plain', '--no-legend',
                        f'devbox-{name}*', f'devbox@{name}.*', f'devbox-tmux@{name}.*')
    return [s.split()[0] for s in listing.splitlines() if s.strip()]

def rpc(endpoint, instance, version, pid, method, params):
    # Like owned_rpc, but only this child daemon and the app's agent methods.
    with socket.socket(socket.AF_UNIX) as sock:
        sock.settimeout(120)
        sock.connect(str(endpoint))
        peer = struct.unpack('3i', sock.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, 12))
        require(peer[:2] == (pid, os.getuid()), 'rpc')
        with sock.makefile('rb') as stream:
            def exchange(**frame):
                body = json.dumps(frame).encode()
                sock.sendall(struct.pack('<IBI', len(body) + 5, 0, 0) + body)
                for _ in range(64):
                    size, kind, _ = struct.unpack('<IBI', stream.read(9))
                    require(kind == 0 and 5 <= size <= 1048581, 'rpc')
                    reply = json.loads(stream.read(size - 5))
                    if reply['type'] != 'event':
                        return reply
                raise Stop('rpc')
            hello = exchange(type='hello', client='dev', instance=instance, version=version, protocol=1)
            require(hello['type'] == 'welcome' and hello['version'] == version and hello['protocol'] == 1, 'rpc')
            reply = exchange(type='request', id=1, method='agents.' + method, params=params)
            require(reply['type'] == 'response' and reply['id'] == 1, 'rpc')
            if 'error' in reply:
                code = reply['error']['code'].removeprefix('agents.')
                raise Stop({'folder_trust': 'trust', 'setting_widens': 'permission', 'awaiting_input': 'question',
                            'image_refused': 'image', 'images_unsupported': 'image'}.get(code, 'rpc'))
            return reply['result']

class Box:
    """The parent keeps ownership handles, IDs and markers only for the life of this process."""
    def __init__(self, root):
        self.root, self.name = root, root.name
        require(re.fullmatch(r'test-[a-f0-9]{8,16}', self.name), 'folder')
        self.socket = root / 'run' / f'devbox-{self.name}.sock'
        self.db = root / 'data' / 'devbox' / self.name / 'devbox.db'
        self.server = Path(f'/tmp/tmux-{os.getuid()}/devbox-{self.name}')
        self.children = []
        self.owned = self.server_stat = self.sha = None

    def prepare(self):
        name, root = self.name, self.root
        runtime = Path(os.getenv('XDG_RUNTIME_DIR', f'/run/user/{os.getuid()}'))
        require(not units(name) and not any(os.path.lexists(p) for p in (
            self.server, *(runtime / f'devbox-{name}{suffix}' for suffix in ('.lock', '.sock', '-agents')),
            Path.home() / f'devbox-{name}-work', Path(f'/run/user/{os.getuid()}/devbox-{name}.sock'),
            *(Path.home() / d / 'devbox' / name for d in ('.config', '.local/share', '.local/state')))), 'running')
        root.mkdir(mode=0o700)
        self.owned = root.lstat()
        self.env = {k: v for k, v in os.environ.items()
                    if not k.startswith(('DEVBOX_', 'GIT_', 'TMUX', 'VITE_'))}
        self.env.update(DEVBOX_INSTANCE=name, DBUS_SESSION_BUS_ADDRESS=f'unix:path=/run/user/{os.getuid()}/bus')
        for var, folder in zip(('RUNTIME_DIR', 'CONFIG_HOME', 'DATA_HOME', 'STATE_HOME', 'CACHE_HOME'),
                               ('run', 'config', 'data', 'state', 'cache')):
            (root / folder).mkdir(mode=0o700)
            self.env['XDG_' + var] = str(root / folder)
        (root / 'run/systemd').mkdir()
        (root / 'run/systemd/private').symlink_to(f'/run/user/{os.getuid()}/systemd/private')
        (root / 'notes').mkdir(mode=0o700)
        config = root / 'config/devbox'
        (config / name).mkdir(parents=True)
        (config / 'config.toml').write_text(f'[notes]\nvault="{root}/notes"\n[projects]\nroots=[]\n')
        shutil.copyfile(REPO / 'crates/terminal/assets/tmux.conf', config / name / 'tmux.conf')
        (root / 'red.png').write_bytes(red_png())
        for tool in LIMIT:
            work = work_folder(root, tool)
            work.mkdir(parents=True)
            work.with_name('child').mkdir()

    def launch(self, *args, cwd=None, **env):
        child = sp.Popen(args, cwd=cwd or self.root, env=self.env | env, stdin=sp.DEVNULL,
                         stdout=sp.DEVNULL, stderr=sp.DEVNULL, start_new_session=True)
        self.children.append((child, process_start(child.pid)))
        return child

    def start(self, binary, watch=False):
        self.binary = binary
        self.sha = sp.check_output(['git', 'rev-parse', 'HEAD'], cwd=REPO, text=True, stderr=sp.DEVNULL).strip()
        require(re.fullmatch('[a-f0-9]{40}', self.sha), 'version')
        self.version = json.loads((REPO / 'app/package.json').read_text())['version']
        require(not os.path.lexists(self.server) and not units(self.name), 'running')
        self.tmux = self.launch('tmux', '-D', '-L', 'devbox-' + self.name, '-f',
                                self.root / 'config/devbox' / self.name / 'tmux.conf')
        until(lambda: self.server.is_socket() and self.tmux.poll() is None)
        with socket.socket(socket.AF_UNIX) as peer:
            peer.connect(str(self.server))
            require(struct.unpack('3i', peer.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, 12))[0]
                    == self.tmux.pid, 'running')
            self.server_stat = self.server.lstat()
        self.daemon = self.launch(binary, 'daemon', '--foreground')
        until(lambda: self.daemon.poll() is None and self.socket.is_socket())
        if watch:
            token = secrets.token_hex(24)
            self.launch(binary, 'dev-gateway', '--port', '1451', '--token', token, '--origin', 'http://127.0.0.1:1450')
            self.launch('node', 'node_modules/vite/bin/vite.js', '--config', 'e2e/vite.config.ts',
                        '--host', '127.0.0.1', cwd=REPO / 'app', VITE_DEVBOX_INSTANCE=self.name,
                        VITE_DEVBOX_WS='ws://127.0.0.1:1451/ws?token=' + token,
                        DEVBOX_E2E_VITE_CACHE=str(self.root / 'cache/vite'))

    def rpc(self, method, **params):
        require(all(c.poll() is None for c, _ in self.children), 'running')
        return rpc(self.socket, self.name, self.version, self.daemon.pid, method, params)

    def stored(self, task):
        # RPC has the Devbox task ID. Only the private DB also has the tool's ID and send count.
        with closing(sqlite3.connect(self.db.as_uri() + '?mode=ro', uri=True)) as db:
            return db.execute("""SELECT json_extract(body,'$.conversation.id'),json_extract(body,'$.sends'),
                                 (SELECT count(*) FROM agents_instructions WHERE chat=?)
                                 FROM agents_chats WHERE id=?""", (task, task)).fetchone()

    def dispatched(self, task):
        # mark_sending increments sends before write_parent checks the grant again.
        # Off can still withdraw it until the host has taken the instruction.
        with closing(sqlite3.connect(self.db.as_uri() + '?mode=ro', uri=True)) as db:
            state, sent, written = db.execute("""
                SELECT i.state, json_extract(c.body,'$.sentWrite'), json_extract(c.body,'$.written')
                FROM agents_chats c JOIN agents_instructions i ON i.chat=c.id WHERE c.id=?
            """, (task,)).fetchone()
        require(state in ('sending', 'accepted'), 'delivery')
        return state == 'accepted' or written == sent > 0

    def check_calls(self, parent):
        # An outstanding host call may not have reached the parent's timeline yet.
        with closing(sqlite3.connect(self.db.as_uri() + '?mode=ro', uri=True)) as db:
            pending = db.execute("""SELECT 1 FROM agents_calls WHERE parent=? AND state='asked'
                                    AND json_extract(body,'$.name')='send_child'""", (parent,))
            require(not pending.fetchone(), 'child-count')

    def opened_version(self, task):
        with closing(sqlite3.connect(self.db.as_uri() + '?mode=ro', uri=True)) as db:
            return db.execute("SELECT json_extract(body,'$.version') FROM agents_chats WHERE id=?", (task,)).fetchone()[0]

    def scopes(self, task):
        return [unit for unit in units(self.name) if re.fullmatch(
            rf'devbox-{self.name}-agent-{re.escape(task)}-[1-9]\d*\.scope', unit)]

    def stop(self):
        errors = []
        for child, start in reversed(self.children):
            try:
                if child.poll() is None:
                    require(process_start(child.pid) == start, 'cleanup')
                    child.terminate()
                    try:
                        child.wait(12)
                    except sp.TimeoutExpired:
                        require(process_start(child.pid) == start, 'cleanup')
                        child.kill()
                        child.wait(5)
            except Exception:
                errors.append('process')
        if self.db.exists() and units(self.name):
            with closing(sqlite3.connect(self.db.as_uri() + '?mode=ro', uri=True)) as db:
                for task, in db.execute('SELECT id FROM agents_tasks'):
                    for unit in self.scopes(task):
                        systemctl('stop', unit)
        if self.server_stat and self.tmux.poll() is not None and os.path.lexists(self.server):
            require(os.path.samestat(self.server.lstat(), self.server_stat), 'cleanup')
            self.server.unlink()
        require(not errors and not units(self.name) and not os.path.lexists(self.server), 'cleanup')
        self.children.clear()

    def finish(self):
        if self.owned:
            require(os.path.samestat(self.root.lstat(), self.owned), 'cleanup')
            if self.children:
                self.stop()
            shutil.rmtree(self.root)
            self.owned = None
