from pathlib import Path
import a8_decision
import a8_window
import json


def a8_stat(pid, comm, ppid, start, cminflt=0, cticks=0):
    """One /proc/<pid>/stat line with A8's fields where proc(5) puts them (ppid 4, cminflt 11, cutime 16, starttime 22)."""
    return '%d (%s) S %d 1 1 0 -1 4194560 100 %d 0 0 10 5 %d 0 20 0 8 0 %d 1000 100\n' % (pid, comm, ppid, cminflt, cticks, start)


class A8Proc:
    """A fake /proc in a temporary folder, read the same way as the real one (exe is a link to a file)."""

    def __init__(self, root):
        self.root = Path(root) / 'proc'
        self.root.mkdir()
        (self.root / 'uptime').write_text('100.00 50.00\n')  # boot + 100 s: 10000 clock ticks
        self.bin = Path(root) / 'bin'
        self.bin.mkdir()

    def binary(self, name):
        path = self.bin / name
        if not path.exists():
            path.write_bytes(b'x')
            path.chmod(0o755)
        return path

    def process(self, pid, comm, ppid, start, exe, cmdline=(), io=None, environ=None, tasks=None, cminflt=0, cticks=0):
        folder = self.root / str(pid)
        folder.mkdir(exist_ok=True)
        (folder / 'stat').write_text(a8_stat(pid, comm, ppid, start, cminflt, cticks))
        link = folder / 'exe'
        if link.is_symlink():
            link.unlink()
        link.symlink_to(exe)
        (folder / 'cmdline').write_bytes(b''.join(item.encode() + b'\0' for item in cmdline))
        if io is not None:
            (folder / 'io').write_text('rchar: %d\nwchar: %d\nsyscr: 3\n' % io)
        if environ is not None:
            (folder / 'environ').write_bytes(b''.join(item.encode() + b'\0' for item in environ))
        for tid, kids in (tasks or {}).items():
            (folder / 'task' / str(tid)).mkdir(parents=True, exist_ok=True)
            (folder / 'task' / str(tid) / 'children').write_text(''.join('%d ' % kid for kid in kids))
        return folder


def a8_phase(name, children=0, rate=1000.0, step=0.1, bridges=1, per=None, reads=0.02):
    kind, command, seconds = {p[0]: p[1:] for p in a8_decision.PLAN}[name]
    if per is None:
        # A shown window reads every 3 s; a hidden one only has its event stream.
        per = [rate * 3 if k % 3 == 0 else 0 for k in range(int(seconds))] if kind == 'visible' and rate >= 1000 else [rate] * int(seconds)
    return {'phase': name, 'kind': kind, 'seconds': seconds, 'children': children, 'childTimes': [], 'childArgs': [],
            'bridgeBytes': rate * seconds, 'bridgeRate': rate,
            'bridgePerSecond': per, 'bridges': bridges, 'reaped': {'cminflt': 7, 'cticks': 1},
            'samples': int(seconds * 10), 'maxStepSeconds': step, 'childReads': int(seconds * 50), 'maxChildGapSeconds': reads,
            'bridgeReconnects': 0}


def a8_frozen(name, **change):
    """A shown phase of a window that does not poll: its bridge as quiet as a hidden phase's."""
    return a8_phase(name, rate=40.0, **change)


def a8_ctx(**phases):
    good = {'V0': a8_phase('V0'), 'H1': a8_phase('H1', rate=40.0), 'S1': a8_phase('S1'), 'M1': a8_phase('M1', rate=40.0),
            'R1': a8_phase('R1')}
    for name, value in phases.items():
        if value is None:
            good.pop(name)
        else:
            good[name] = value
    return {'a2': 'PASS', 'ready': None, 'steps': [{'phase': p[0], 'problem': None} for p in a8_decision.PLAN], 'phases': good,
            'daemonChanged': None}


def a8_ready(pid=31, hwnd=777, **change):
    ready = {'event': 'ready', 'ok': True, 'pid': pid, 'executable': 'C:\\L\\DevboxAccept-s7-x\\Devbox.exe', 'startedUtc': '2026-11-26T01:02:03.0000000Z',
             'hwnd': hwnd, 'class': 'Tauri Window', 'title': 'devbox', 'trayWindows': 1, 'state': {'pid': pid, 'visible': True, 'iconic': False, 'class': 'Tauri Window'}}
    ready.update(change)
    return ready


A8_LAUNCH = {'pid': 31, 'executable': 'C:\\L\\DevboxAccept-s7-x\\Devbox.exe', 'startedUtc': '2026-11-26T01:02:03.0000000Z'}


class A8World:
    """The owned app as A8 drives it, in fake time. `fixed`: its display polls run only while its window shows (the #678
    fix); `leaky`: they never stop (no fix); `frozen`: they stop at the first hide and never come back (a window that
    wrongly believes it is hidden). `drop`: commands the agent never answers; `gone`: the command after which the window is
    no longer the owned app's. `inputs`: when the user typed or moved the mouse; `alt`: the app's own Alt when the second
    start takes the foreground (an input too); `race`: how many window changes meet input between the gate's check and
    the agent's own."""

    def __init__(self, clock, product='fixed', drop=(), gone=None, inputs=(), alt=False, race=0):
        self.clock, self.product, self.drop, self.gone = clock, product, set(drop), gone
        self.inputs, self.alt, self.race = list(inputs), alt, race
        self.visible, self.iconic, self.lost = True, False, False
        self.changes = [(clock.now, True)]
        self.began, self.count = clock.now, 0

    def ms(self, at=None):
        return round(((self.clock.now if at is None else at) - self.began) * 1000, 1)

    def idle_ms(self):
        last = max([t for t in self.inputs if t <= self.clock.now], default=self.clock.now - 3600)
        return int((self.clock.now - last) * 1000)

    def state(self):
        return {'pid': 0 if self.lost else 31, 'visible': self.visible, 'iconic': self.iconic, 'class': '' if self.lost else 'Tauri Window'}

    def polling_at(self, t):
        shown = [value for when, value in self.changes if when <= t][-1]
        if self.product == 'leaky':
            return True
        if self.product == 'frozen':
            return shown and all(value for when, value in self.changes if when <= t)
        return shown

    def answer(self, command):
        self.count += 1  # the agent numbers every line it reads, answered or not
        self.clock.now += 0.15  # the agent's own work: the re-checks, the action and the bounded wait for its effect
        if command in self.drop:
            return None
        return dict(self.act(command), ms=self.ms(), n=self.count)

    def act(self, command):
        if command == 'idle':
            return {'event': 'idle', 'idleMs': self.idle_ms()}
        if command in ('state', 'end'):
            return {'event': command, 'state': self.state(), 'why': 'the handle is no longer a window' if self.lost else None}
        before = self.state()
        if self.race and command in a8_window.GATED:
            self.race -= 1
            self.inputs.append(self.clock.now - 0.12)
        if not self.lost and command != self.gone and self.idle_ms() < 30000:
            return {'event': command, 'before': before, 'userActive': True, 'idleMs': self.idle_ms()}
        acted = self.clock.now - 0.1
        if command == self.gone:
            self.lost = True
        elif command == 'close':
            self.visible = False
        elif command == 'launch':
            self.visible, self.iconic = True, False
        elif command == 'minimize':
            self.iconic = True
        elif command == 'restore':
            self.iconic = False
        shown = self.visible and not self.iconic and not self.lost
        if shown != self.changes[-1][1]:
            self.changes.append((acted, shown))
        row = {'event': command, 'before': before, 'after': self.state(), 'reachedMs': 40.0, 'actedMs': self.ms(acted)}
        if command == 'launch':
            if self.alt:
                self.inputs.append(acted)
            row.update(started=True, second={'pid': 99, 'exited': True, 'exitCode': 0}, idleAfterMs=self.idle_ms())
        else:
            row.update(posted=True, postError=0)
        return row


class A8Process:
    """The agent's LineProcess: each command's answer comes from the world."""

    def __init__(self, world, ready):
        self.world, self.sent, self.closed = world, [], None
        self.lines = [json.dumps(ready), 'Windows PowerShell noise']

    def send(self, line):
        self.sent.append(line)
        answer = self.world.answer(line)
        if answer is not None:
            self.lines.append(json.dumps(answer))

    def read_json(self, index, timeout):
        if index >= len(self.lines):
            self.world.clock.now += timeout  # the whole bound passes, as LineProcess.read_json waits it out
            raise TimeoutError('Owned fixture line %d not received' % index)
        return json.loads(self.lines[index])

    def close(self, timeout=20):
        self.closed = timeout
        return 0


class A8Samples:
    """What the Sampler would have read from the world, built when it finishes: a sample every 0.1 s; a poll (3000 bridge
    bytes) 0.3 s after the polls start and every 3 s after, with one `docker` child living 0.3 s when the last one is 30 s
    old; 20 bytes of events per sample."""

    def __init__(self, world, daemon, proc=None, clock=None):
        self.world, self.clock, self.rows, self.children, self.bridges, self.scans = world, clock, [], {}, {}, []
        self.count, self.errors, self.first_error, self.changed, self.scan_errors, self.first_scan_error = 0, 0, None, None, 0, None

    def start(self):
        self.began = self.clock.now
        return self

    def finish(self):
        t, due, pid, was, child = self.began, None, 6000, False, None
        bridge = {'pid': 900, 'start': 1, 'first': self.began, 'last': self.began, 'gone': None, 'base': 0, 'total': 0}
        while t < self.clock.now:
            polling = self.world.polling_at(t)
            if polling and not was:
                due = t + 0.3
            was, moved = polling, 20
            if polling and t >= due:
                if child is None or t - child >= 30.0:
                    pid, child = pid + 1, t
                    self.children[(pid, pid)] = {'pid': pid, 'start': pid, 'first': t, 'last': t + 0.3, 'comm': 'docker', 'docker': True,
                                                 'args': ['ps', '--format', 'json']}
                moved, due = moved + 3000, due + 3.0
            alive = sum(1 for c in self.children.values() if c['first'] <= t <= c['last'])
            self.rows.append([t, alive, moved, 100 + pid, 0])
            bridge['total'] += moved
            bridge['last'] = t
            t += 0.1
        self.bridges[(900, 1)] = bridge
        self.count = len(self.rows)
        self.scans = [self.began + k * 0.02 for k in range(int((self.clock.now - self.began) / 0.02) + 1)]
        return self
