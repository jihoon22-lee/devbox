"""WSL conversation checklist. See conversation_use.md. Explicit interactive use only."""
from collections import Counter
from contextlib import closing, suppress
import base64, hashlib, json, os
from pathlib import Path
import re, secrets, shutil, signal
import socket, sqlite3, struct
import subprocess as sp
import sys, time, uuid, zlib

from common import process_start

REPO = Path(__file__).resolve().parents[2]
LIMIT = dict(codex=10, claude=10, opencode=8, antigravity=8, pi=8, omp=9)
PERMISSION = dict(zip(LIMIT, ('read-only', 'plan', 'ask', 'plan', 'unasked', 'always-ask')))
CHILD = dict(codex='claude', claude='codex', pi='omp')
METHOD = dict(zip(LIMIT, ('app-server', 'stream-json', 'acp', 'acp', 'rpc', 'rpc')))
REASONS = set(('ok budget duplicate login trust permission question settings folder tool session '
               'running existing delivery marker image timeout rpc failure child-count unsupported '
               'ended skipped aborted cleanup version').split())

class Stop(Exception):
    pass

def require(ok, why):
    if not ok:
        raise Stop(why)

def until(check, delay=.15):
    end = time.monotonic() + 150
    while time.monotonic() < end:
        if result := check():
            return result
        time.sleep(delay)
    raise Stop('timeout')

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
            work = Journey(self, tool, Counter()).work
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

class Journey:
    def __init__(self, box, tool, counts):
        self.box, self.tool, self.counts = box, tool, counts
        self.work = box.root / tool / ('작업' if tool == 'claude' else 'work')
        self.settings = dict(permission=PERMISSION[tool])
        self.marker = secrets.token_hex(6)
        self.sent, self.number, self.expected = set(), 1, 0
        self.version = self.task = self.cid = None
        self.started, self.failed, self.aborted = 0, False, False

    def reserve(self, action, child=None, optional=False):
        require(action not in self.sent, 'duplicate')
        cost = Counter([self.tool] + ([child] * 3 if child else []))
        if any(self.counts[k] + n > LIMIT[k] for k, n in cost.items()):
            require(optional, 'budget')
            return False
        self.sent.add(action)
        self.counts.update(cost)
        return True

    def step(self, number, *settings):
        require(not self.failed and self.number == number and number in range(1, 7), 'duplicate')
        before, start = self.counts.copy(), time.monotonic()
        try:
            action = (self.first, self.picture, self.resume, self.delegate, self.terminal, self.take)[number-1]
            reason = action(*settings) or 'ok'
            require(reason in REASONS, 'failure')
            verdict = 'PASS' if reason == 'ok' else 'NOT_RUN'
        except (KeyboardInterrupt, SystemExit, EOFError):
            self.failed = self.aborted = True
            verdict, reason = 'FAIL', 'aborted'
        except Exception as error:
            self.failed = True
            verdict = 'FAIL'
            reason = str(error) if isinstance(error, Stop) and str(error) in REASONS else 'failure'
        self.number += 1
        peak = None
        if isinstance(self.box, Box) and self.box.children and self.box.daemon.poll() is None:
            with suppress(OSError, TypeError):
                status = Path(f'/proc/{self.box.daemon.pid}/status').read_text()
                peak = int(re.search(r'VmHWM:\s+(\d+)', status)[1])
        return dict(source=self.box.sha, tool=self.tool, version=self.version, connection=METHOD[self.tool],
                    step=number, counts=dict(self.counts - before), modelCalls=None,
                    childrenStarted=self.started if number == 4 else None,
                    verdict=verdict, reason=reason, daemonPeakKiB=peak, ms=round((time.monotonic() - start) * 1000))

    def call(self, method, **params):
        return self.box.rpc(method, id=self.task, **params)

    def check_task(self, task, mode='chat'):
        require(task['workdir'] == str(self.work) and not self.work.is_symlink(), 'folder')
        require(task['profile'] == self.tool, 'tool')
        require(task['mode'] == mode, 'running')
        require(task['id'] == self.task, 'session')
        return task

    def snapshot(self, ready=True):
        chat = self.call('conversation')
        require(chat['tool'] == self.tool and chat['id'] == self.task, 'tool')
        why = (chat['failure'] or {}).get('why', {}).get('type')
        require(why != 'signIn', 'login')
        require(why != 'folderFiles' and chat['queue']['paused'] != 'trust', 'trust')
        require(not chat['failure'] and chat['process'] in ('starting', 'on'), 'failure')
        require(not chat['requests'], 'question')
        require(not any(p['state'] in ('refused', 'confirm') for p in chat['pending']), 'settings')
        if chat['process'] != 'on':
            return None
        chosen, reported = chat['chosen'], chat['reported']
        permission = self.settings['permission']
        require(chosen.get('permission') == permission and
                reported.get('permission', {'value': permission}).get('value') == permission and
                (chat['carried'] or {}).get('permission', permission) == permission, 'permission')
        if ready and (chat['turn'] or chat['sending'] is not None or chat['queue']['items']):
            return None
        require(chosen == self.settings, 'settings')
        if not chat['pending'] and not chat['turn']:
            for key in ('model', 'effort'):
                if key in chosen:
                    require(reported.get(key, chosen[key]) == chosen[key], 'settings')
        return chat

    def verify(self):
        task = self.check_task(self.call('get'))
        require(task['state'] not in ('waiting', 'failed', 'closed'), 'question')
        cid, sent, rows = self.box.stored(self.task)
        require(sent == rows == self.expected, 'delivery')
        if cid and self.cid is None:
            self.cid = cid
        require(cid == self.cid and (cid or not self.expected), 'session')
        require(self.box.scopes(self.task), 'running')

    def items(self):
        page = self.call('timeline', limit=100)
        require(not page['more'], 'delivery')
        items = [r['body'] for r in page['items']]
        for item in items:
            require(item.get('level') != 'error' and item.get('code') not in ('retrying', 'turnFailed'), 'failure')
            if item['kind'] in ('answer', 'notice'):
                require(not re.search(r'sign ?in|log ?in|/login|로그인|인증 필요', item['text'], re.I), 'login')
                require(not re.search(r'trust this|폴더를 신뢰', item['text'], re.I), 'trust')
        return items

    def open(self, past=False, **options):
        target = dict(kind='directory', path=str(self.work), projectId=None)
        if past:
            def released():
                state = self.call('past')['carryOn']
                if state.get('reason') == 'running' or self.box.scopes(self.task):
                    return False
                require(state['state'] == 'ready', 'running')
                return state
            carry = until(released)
            target = dict(kind='past', task=self.task, alone=carry['alone'])
        task = self.box.rpc('start', target=target, title=None if past else '확인', profile=self.tool,
                            prompt='', mode='chat', settings=self.settings, requestId=uuid.uuid4().hex, **options)
        if past:
            require(task.get('continues') == self.task, 'session')
        self.task, self.expected = task['id'], 0
        self.check_task(task)
        until(self.snapshot)
        self.verify()

    def close(self):
        require(self.check_task(self.call('close', stopRunning=False))['state'] == 'closed', 'running')
        until(lambda: not self.box.scopes(self.task))

    def send(self, action, text, images=None, watch=None):
        chat = until(self.snapshot)
        self.verify()
        start = len(self.items())
        if watch:
            require(action == 'delegate' and action in self.sent and not self.expected, 'duplicate')
        else:
            self.reserve(action)
        response = self.call('submit', generation=chat['generation'], requestId=uuid.uuid4().hex,
                             how=dict(type='send'), content=dict(type='text', text=text, images=images or []))
        require(response['state'] in ('queued', 'sending', 'accepted'), 'delivery')
        self.expected += 1
        interrupted = False

        def done():
            nonlocal interrupted
            now = self.snapshot(False)
            if not now or (watch and not watch()):
                return False
            if action == 'stop' and now['turn'] and not interrupted:
                self.call('interrupt', generation=now['generation'], what=dict(type='turn', turn=now['turn']['id']))
                interrupted = True
            if now['turn'] or now['sending'] is not None or now['queue']['items']:
                return False
            self.verify()
            rows = self.items()[start:]
            require(sum(r['kind'] == 'user' for r in rows) == 1, 'delivery')
            if action == 'stop':
                return 'ok' if interrupted and any(r.get('code') == 'turnStopped' for r in rows) else 'ended'
            answers = [r['text'] for r in rows if r['kind'] == 'answer']
            require(answers and not now['pending'], 'delivery')
            return answers[-1]
        return until(done, .03 if watch else .15)

    def first(self):
        require(not any(self.work.iterdir()), 'folder')
        cap = self.box.rpc('capabilities', profile=self.tool, fresh=True)
        require(cap['state'] != 'signIn', 'login')
        require(cap['state'] == 'ready', 'tool')
        version = cap['version'] or ''
        require(re.fullmatch(r'\d{1,5}\.\d{1,5}\.\d{1,5}', version), 'version')
        self.version = version
        require(any(p['value'] == self.settings['permission'] for p in cap['permissions']), 'permission')
        self.open()
        answer = self.send('first', f'아무 작업도 하지 말고 표식 {self.marker}만 기억하고 한 줄로 그대로 답하세요.')
        require(self.marker in answer, 'marker')

    def picture(self, model=None, effort=None):
        chat = until(self.snapshot)
        self.verify()
        if model:
            offered = next((m for m in chat['models'] or [] if m['value'] == model), None)
            require(offered and model != chat['reported'].get('model') and
                    (not effort or effort in offered['efforts']), 'settings')
            for key, value in [('model', model), ('effort', effort)]:
                if value:
                    self.call('configure', generation=chat['generation'], version=chat['settingsVersion'],
                              change=dict(type='set', key=key, value=value))
                    self.settings[key] = value
                    chat = until(self.snapshot)
        images = []
        if chat['features']['images']:
            data, image = (self.box.root / 'red.png').read_bytes(), str(uuid.uuid4())
            try:
                attached = self.call('attach', name='image.png', image=image, offset=0, size=len(data),
                                     sha256=hashlib.sha256(data).hexdigest(), data=base64.b64encode(data).decode())
                require(attached['done']['id'] == image and attached['received'] == len(data), 'delivery')
                images.append(image)
            except Stop as error:
                if str(error) != 'image':
                    raise
        question = '그림의 색과 첫 표식' if images else '첫 표식'
        answer = self.send('picture', f'아무 작업도 하지 말고 {question}을 한 줄로 답하세요.', images)
        require(self.marker in answer, 'marker')
        if not images:
            return 'image'
        require(re.search('빨강|빨간|빨갛|붉|적색|red', answer, re.I), 'image')

    def resume(self, terminal=False):
        if not terminal:
            until(self.snapshot)
            self.verify()
            self.close()
        self.open(True)
        marker = self.second if terminal else self.marker
        history = [r['text'] for r in self.items() if r['kind'] == 'answer']
        if not any(marker in answer for answer in history):
            which = '터미널에서 마지막으로 준' if terminal else '첫'
            answer = self.send('back' if terminal else 'resume', f'아무 작업도 하지 말고 {which} 표식만 답하세요.')
            require(marker in answer, 'marker')
        self.verify()
        if not terminal:
            self.close()

    def delegate(self, skip=None):
        child = CHILD.get(self.tool, self.tool)
        if skip == 'skip':
            return 'skipped'
        require(skip is None, 'settings')
        if not self.reserve('delegate', child, optional=True):
            return 'budget'
        pair = dict(name='check', profile=child, settings=dict(permission=PERMISSION[child]),
                    place=dict(kind='folder', path=str(self.work.with_name('child'))),
                    shared=False, confirm=True, step='reads')
        self.started = None
        self.open(True, delegation=[pair])
        info, generation = self.call('delegation'), until(self.snapshot)['generation']
        switched = False

        def switch(final=False):
            nonlocal switched
            if not switched:
                bound = [] if final else [i for i in self.call('children')['children'] if i['task']]
                # Off withdraws a queued instruction. A task ID alone precedes the first send.
                if len(bound) == 1 and bound[0]['state'] in ('preparing', 'running') and not self.box.stored(bound[0]['task'])[1]:
                    return False
                if final or bound:
                    switched = True
                    self.call('set_delegation', generation=generation, version=info['version'], enabled=False, pairs=[])
            return True

        try:
            require(info['enabled'] and info['limit'] == 3 and not info['used'], 'child-count')
            answer = self.send('delegate', '등록한 대상 한 곳에 ‘둘 더하기 셋의 답만 말하고 아무 작업도 하지 마세요’를 한 번 맡겨 답만 알려 주세요.', watch=switch)
        finally:
            switch(True)
            result = self.call('children')
            tasks = [i['task'] for i in result['children'] if i['task']]
            self.started = len(tasks)
            require(not result['enabled'] and self.started == result['used'] <= 3, 'child-count')
            charged = sum(max(1, *self.box.stored(task)[1:]) for task in tasks)
            self.counts[child] -= 3 - charged
            require(self.started <= 1 and charged == self.started, 'child-count')
        require(self.started == 1, 'child-count')
        def settled():
            item = self.call('children')['children'][0]
            return item if item['state'] not in ('preparing', 'running') else None
        item = until(settled)
        require(item['task'] == tasks[0] and item['profile'] == child and item['folder'] == pair['place']['path']
                and item['state'] == 'finished' and self.box.stored(tasks[0])[1:] == (1, 1), 'delivery')
        require(self.box.rpc('get', id=tasks[0])['delegatedBy'] == self.task, 'session')
        require(self.box.rpc('close', id=tasks[0], stopRunning=False)['state'] == 'closed', 'running')
        require(answer.strip() == '5' and (item['answer'] or '').strip() == '5', 'delivery')

    def terminal(self):
        if 'delegate' not in self.sent:
            self.open(True)
        until(self.snapshot)
        self.verify()
        plan = self.call('terminal_plan')
        perm = self.settings['permission']
        require(plan['used'] and not plan.get('needsConfirmation'), 'trust')
        require(plan['rightsKnown'] and not plan['rights'] and plan.get('chosenPermission') == perm
                and plan.get('currentPermission', perm) == perm and plan.get('carriedPermission', perm) == perm,
                'permission')
        result = self.call('to_terminal', generation=plan['generation'], plan=plan['plan'], stopRunning=False)
        task = self.check_task(result['task'], 'cli')
        session = json.loads(self.cid)['id'] if self.tool in ('pi', 'omp') else self.cid
        require(task['sessionId'] == session and not result['withdrawn'], 'session')
        require(result.get('carriedPermission', perm) == perm, 'permission')
        require(input('같은 대화·권한·빈 입력칸 확인 후 ready > ') == 'ready', 'question')
        task = self.check_task(self.call('get'), 'cli')
        require(task['sessionId'] == session and not task['toolExited'] and task['state'] in ('idle', 'running'), 'running')
        require(self.box.scopes(self.task), 'running')
        before = len(task['followUps'])
        self.second = secrets.token_hex(6)
        self.reserve('terminal')
        self.call('send', text=f'아무 작업도 하지 말고 표식 {self.second}만 기억하고 한 줄로 그대로 답하세요.')
        require(input('답 확인과 도구 정상 종료 후 closed > ') == 'closed', 'question')
        task = self.check_task(self.call('get'), 'cli')
        require(task['toolExited'] and task['sessionId'] == session, 'running')
        require(len(task['followUps']) == before + 1 and self.second in task['followUps'][-1]['text']
                and task['followUps'][-1]['delivery'] == 'delivered', 'delivery')
        ended = self.call('close', stopRunning=False)
        require(ended['state'] == 'closed' and ended['sessionId'] == session, 'running')
        self.resume(True)
        reason = self.send('stop', '아무 작업도 하지 말고 1부터 20까지 한 줄씩 세세요.')
        self.close()
        return reason

    def check_import(self, result):
        require(result['existing'] is False, 'existing')
        task = result['task']
        self.task = task['id']
        self.check_task(task)
        require(task.get('imported') and task['state'] == 'closed' and not task.get('terminalId'), 'running')
        require(self.box.stored(self.task) == (self.cid, 0, 0), 'session')

    def take(self):
        if self.tool in ('pi', 'omp'):
            return 'unsupported'
        task = self.check_task(self.call('get'))
        require(task['state'] == 'closed' and not self.box.scopes(self.task), 'running')
        require(self.call('past')['carryOn']['state'] == 'ready', 'running')
        original, previous = self.box, self.task
        require(original.stored(previous) == (self.cid, self.expected, self.expected), 'session')
        self.box = new_box()
        try:
            self.box.prepare()
            # Keep the tool's XDG history, use a different Devbox instance (empty DB).
            self.box.env['XDG_DATA_HOME'] = str(original.root / 'data')
            self.box.db = original.db.parent.parent / self.box.name / 'devbox.db'
            require(not os.path.lexists(self.box.db.parent), 'existing')
            self.box.start(original.binary)
            params = dict(profile=self.tool, folder=str(self.work))
            def listed():
                found = self.box.rpc('import_candidates', **params)
                if self.tool == 'claude':
                    require(found['state'] == 'byId', 'session')
                    return False
                require(found['state'] == 'list', 'session')
                require([i['task'] for i in found['items'] if i['id'] == self.cid] == [None], 'existing')
                return found['alone']
            alone = listed()
            require(not alone or not units(original.name), 'running')
            self.check_import(self.box.rpc('import_session', **params, projectId=None,
                                           requestId=uuid.uuid4().hex, conversation=self.cid, alone=alone))
            if self.tool != 'claude':
                answers = [r['text'] for r in self.items() if r['kind'] == 'answer']
                require(answers and any(self.second in text for text in answers), 'marker')
            require(self.box.rpc('history_delete', ids=[self.task])['deleted'] == [self.task], 'session')
            listed()
            require(original.rpc('past', id=previous)['carryOn']['state'] == 'ready', 'session')
        finally:
            other, self.box = self.box, original
            other.finish()

def new_box():
    return Box(Path('/tmp') / ('test-' + secrets.token_hex(6)))

def run(binary, output, watch):
    box, counts = new_box(), Counter()
    journeys = {name: Journey(box, name, counts) for name in LIMIT}
    with open(output, 'x', encoding='utf-8') as log:
        def record(row):
            print(json.dumps(row), file=log, flush=True)
            print(row['tool'], row['step'], row['verdict'], row['reason'], flush=True)
        try:
            box.prepare()
            box.start(binary, watch)
            print('OpenCode 키 만료와 Pi 모델 사용 불가 이력이 있습니다. 질문이 나오면 중단하세요.')
            later = False
            while True:
                words = input('도구와 단계 또는 next / finish > ').split()
                if words == ['finish']:
                    break
                if words == ['next']:
                    require(all(j.failed or j.number in (1, 4) for j in journeys.values()), 'running')
                    require(not later, 'duplicate')
                    later = True
                    box.stop()
                    box.start(binary, watch)
                    continue
                require(len(words) >= 2 and words[0] in LIMIT and words[1] in list('123456'), 'duplicate')
                journey, number = journeys[words[0]], int(words[1])
                require(later == (number > 3) and len(words) <= {2: 4, 4: 3}.get(number, 2), 'settings')
                record(journey.step(number, *words[2:]))
                if journey.aborted:
                    break
        finally:
            box.finish()
            for j in journeys.values():
                for n in range(j.number, 7):
                    record(dict(tool=j.tool, version=j.version, source=box.sha, step=n, counts={}, modelCalls=None,
                                connection=METHOD[j.tool], verdict='NOT_RUN', reason='aborted', ms=0))

if __name__ == '__main__':
    os.umask(0o077)
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(1))
    try:
        require(len(sys.argv) in (4, 5) and sys.argv[1] == 'prepare', 'failure')
        run(Path(sys.argv[2]).resolve(strict=True), sys.argv[3], sys.argv[4:] == ['--watch'])
    except (Exception, KeyboardInterrupt):
        sys.exit('중단됨. 실행 기록과 정리 여부를 확인하세요.')
