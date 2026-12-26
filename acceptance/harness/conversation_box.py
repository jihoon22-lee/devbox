"""Private daemon, RPC and cleanup for conversation_use."""
from collections import Counter
from contextlib import closing, contextmanager, suppress
import fcntl, json, os
from pathlib import Path
import re, secrets, select, shutil, signal, sys
import socket, sqlite3, struct
import subprocess as sp
import time, zlib

CLEANUP = 30
RUNTIME = Path(f'/run/user/{os.getuid()}')
# The tools keep sign-ins here and may renew them, so these stay real. Everything else in the home is a throwaway layer.
STATE = ('.codex', '.claude', '.config/opencode', '.local/share/opencode', '.local/state/opencode', '.gemini', '.pi', '.omp')
# OpenCode follows the XDG folders, which the box points at its own root.
OPENCODE = (('.config/opencode', 'config'), ('.local/share/opencode', 'data'), ('.local/state/opencode', 'state'))


def environment():
    allowed = ('HOME', 'USER', 'LOGNAME', 'PATH', 'SHELL', 'LANG', 'TERM')
    return {k: v for k, v in os.environ.items() if k in allowed or k.startswith('LC_')} | dict(
        XDG_RUNTIME_DIR=str(RUNTIME), DBUS_SESSION_BUS_ADDRESS=f'unix:path={RUNTIME}/bus')


@contextmanager
def defer_interrupt():
    # Don't pass a blocked signal mask to the scope.
    pending = []
    old = {sig: signal.signal(sig, lambda n, _: pending.append(n)) for sig in (signal.SIGINT, signal.SIGTERM)}
    try:
        yield
    finally:
        for sig, handler in old.items():
            signal.signal(sig, handler)
        if pending:
            signal.raise_signal(pending[0])


REPO = Path(__file__).resolve().parents[2]
LIMIT = dict(codex=10, claude=10, opencode=8, antigravity=8, pi=8, omp=9)

@contextmanager
def ledger(path):
    # Append snapshots under one lock. Never truncate a reservation on a crash.
    fd = os.open(path, os.O_CREAT | os.O_APPEND | os.O_RDWR | os.O_NOFOLLOW, 0o600)
    with os.fdopen(fd, 'a+', encoding='ascii') as journal:
        fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
        journal.seek(0)
        counts = Counter()
        for line in journal:
            state = json.loads(line)
            require(line.endswith('\n') and isinstance(state, dict) and all(
                k in LIMIT and type(n) is int and n >= 0 for k, n in state.items()), 'budget')
            counts = Counter(state)

        def sync():
            journal.write(json.dumps(counts) + '\n')
            journal.flush()
            os.fsync(fd)

        if not journal.tell():
            sync()
        directory = os.open(Path(path).parent, os.O_DIRECTORY)
        try:
            os.fsync(directory)
        finally:
            os.close(directory)
        yield counts, sync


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
                           timeout=20, stderr=sp.DEVNULL, env=environment())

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
                            'turn_over': 'turn_over', 'image_refused': 'image', 'images_unsupported': 'image'}.get(code, 'rpc'))
            return reply['result']

class Box:
    """The parent keeps ownership handles, IDs and markers only for the life of this process."""
    def __init__(self, root):
        self.root, self.name = root, root.name
        require(re.fullmatch(r'test-[a-f0-9]{8,16}', self.name), 'folder')
        self.socket = root / 'run' / f'devbox-{self.name}.sock'
        self.db = root / 'data' / 'devbox' / self.name / 'devbox.db'
        self.scope = f'devbox-{self.name}-box.scope'
        self.runner = self.owned = self.sha = self.pid = None

    @defer_interrupt()
    def prepare(self):
        name, root = self.name, self.root
        require(not units(name) and not any(os.path.lexists(p) for p in (
            Path(f'/tmp/tmux-{os.getuid()}/devbox-{name}'),
            *(RUNTIME / f'devbox-{name}{suffix}' for suffix in ('.lock', '.sock', '-agents')),
            Path.home() / f'devbox-{name}-work',
            *(Path.home() / d / 'devbox' / name for d in ('.config', '.local/share', '.local/state')))), 'running')
        root.mkdir(mode=0o700)
        self.owned = root.lstat()
        self.env = environment() | dict(DEVBOX_INSTANCE=name)
        (root / 'tmp').mkdir(mode=0o700)
        for var, folder in zip(('RUNTIME_DIR', 'CONFIG_HOME', 'DATA_HOME', 'STATE_HOME', 'CACHE_HOME'),
                               ('run', 'config', 'data', 'state', 'cache')):
            (root / folder).mkdir(mode=0o700)
            self.env['XDG_' + var] = str(root / folder)
        (root / 'run/systemd').mkdir()
        (root / 'run/systemd/private').symlink_to(RUNTIME / 'systemd/private')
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

    @defer_interrupt()
    def start(self, binary, watch=False):
        self.binary = binary
        self.sha = sp.check_output(['git', 'rev-parse', 'HEAD'], cwd=REPO, text=True, env=environment(),
                                   stdin=sp.DEVNULL, stderr=sp.DEVNULL).strip()
        require(re.fullmatch('[a-f0-9]{40}', self.sha), 'version')
        self.version = json.loads((REPO / 'app/package.json').read_text())['version']
        require(not self.runner and not units(self.name), 'running')
        root, home = self.root, Path(self.env['HOME'])
        args = ['systemd-run', '--user', '--scope', '--quiet', '--collect', '--unit', self.scope,
                '-p', 'TimeoutStopSec=5s', '--', 'bwrap', '--ro-bind', '/', '/', '--dev', '/dev',
                '--overlay-src', home, '--tmp-overlay', home, '--bind', root, root, '--bind', root / 'tmp', '/tmp']
        for folder in STATE:
            args.extend(['--bind-try', home / folder, home / folder])
        for folder, place in OPENCODE:
            args.extend(['--bind-try', home / folder, root / place / 'opencode'])
        args.extend(['--', sys.executable, '-B', Path(__file__).resolve(), binary, str(int(watch))])
        self.runner = sp.Popen(args, cwd=root, env=self.env, stdin=sp.DEVNULL, stdout=sp.PIPE,
                               stderr=sp.DEVNULL, start_new_session=True)
        require(select.select([self.runner.stdout], [], [], 30)[0], 'timeout')
        line = self.runner.stdout.readline().strip()
        require(line.isdigit() and self.scope in units(self.name), 'running')
        self.pid = int(line)

    def rpc(self, method, **params):
        require(self.runner.poll() is None, 'running')
        return rpc(self.socket, self.name, self.version, self.pid, method, params)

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

    @defer_interrupt()
    def stop(self):
        # The box goes first: with its daemon gone, no further tool scope can appear. One that ends by itself is fine too.
        def stopped():
            for unit in units(self.name):
                if unit == self.scope or re.fullmatch(rf'devbox-{self.name}-agent-a[0-9a-f]{{32}}-[1-9]\d*\.scope', unit):
                    with suppress(OSError, sp.SubprocessError):
                        systemctl('stop', unit)
            return not units(self.name)
        with suppress(OSError, sp.SubprocessError):
            systemctl('stop', self.scope)
        until(stopped, timeout=CLEANUP, why='cleanup')
        self.runner.wait(timeout=8)
        self.runner.stdout.close()
        self.runner = self.pid = None

    @defer_interrupt()
    def finish(self):
        if self.runner:
            self.stop()
        if self.owned:
            require(os.path.samestat(self.root.lstat(), self.owned), 'cleanup')
            shutil.rmtree(self.root)
            self.owned = None


def serve(binary, watch):
    # Only this supervisor and its descendants run inside the mount namespace.
    root = Path.cwd()
    box = Box(root)

    def launch(*args, cwd=root, **env):
        return sp.Popen(args, cwd=cwd, env=os.environ | env, stdin=sp.DEVNULL,
                        stdout=sp.DEVNULL, stderr=sp.DEVNULL)

    tmux = launch('tmux', '-D', '-L', 'devbox-' + box.name, '-f', root / 'config/devbox' / box.name / 'tmux.conf')
    server = Path(f'/tmp/tmux-{os.getuid()}/devbox-{box.name}')
    def ready(child, endpoint):
        require(child.poll() is None, 'running')
        if not endpoint.is_socket():
            return False
        with socket.socket(socket.AF_UNIX) as peer:
            if peer.connect_ex(str(endpoint)):
                return False  # next may still see the previous socket before bind
            require(struct.unpack('3i', peer.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, 12))[0]
                    == child.pid, 'running')
        return True
    until(lambda: ready(tmux, server), timeout=10)
    daemon = launch(binary, 'daemon', '--foreground')
    until(lambda: ready(daemon, box.socket), timeout=10)
    services = [tmux, daemon]
    if watch:
        token = secrets.token_hex(24)
        services.append(launch(binary, 'dev-gateway', '--port', '1451', '--token', token,
                               '--origin', 'http://127.0.0.1:1450'))
        services.append(launch('node', 'node_modules/vite/bin/vite.js', '--config', 'e2e/vite.config.ts',
                               '--configLoader', 'runner', '--host', '127.0.0.1', cwd=REPO / 'app',
                               VITE_DEVBOX_INSTANCE=box.name, VITE_DEVBOX_WS='ws://127.0.0.1:1451/ws?token=' + token,
                               DEVBOX_E2E_VITE_CACHE=str(root / 'cache/vite')))
        def listening(port):
            require(all(p.poll() is None for p in services), 'running')
            with socket.socket() as sock:
                return sock.connect_ex(('127.0.0.1', port)) == 0
        until(lambda: listening(1450) and listening(1451), timeout=10)
    print(daemon.pid, flush=True)
    os.wait()


if __name__ == '__main__':
    serve(sys.argv[1], int(sys.argv[2]))
