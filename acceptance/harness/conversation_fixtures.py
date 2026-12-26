"""Only scripted tools. No installed profile, personal home or existing user unit."""
from collections import Counter
import json
import errno
import signal
from http.client import HTTPConnection
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import Mock, patch

import conversation_box as boxes
import conversation_use as use


@unittest.skipUnless(os.environ.get('CONVERSATION_TEST_BIN'), 'local fixture daemon not built')
class ScriptedClaude(unittest.TestCase):
    def test_fake_login_then_synthetic_turn(self):
        box = use.Box(Path(tempfile.gettempdir()) / use.new_box().name)
        try:
            box.prepare()
            home = box.root / 'fake'
            home.mkdir()
            # Private home and an absolute profile. No search for a personal installation.
            fake = use.REPO / 'crates/harness/fixtures/claude/fake-claude.py'
            script = home / 'claude'
            launcher = script.with_suffix('.py')
            launcher.write_text(FAKE_PARENT)
            script.write_text(f'#!/bin/sh\nexec /usr/bin/python3 -B "{launcher}" "{fake}" "$@"\n')
            script.chmod(0o700)
            config = box.root / 'config/devbox/config.toml'
            with config.open('a') as f:
                print(f'[[agents.profiles]]\nid="claude"\nlabel="Fake"\nhooks="claude"\ncommand="{script}"', file=f)
            box.env = {k: v for k, v in box.env.items() if k.startswith('XDG_') or k in ('DEVBOX_INSTANCE', 'DBUS_SESSION_BUS_ADDRESS')}
            box.env.update(HOME=str(home), CLAUDE_CONFIG_DIR=str(home), PATH=f'{home}:/usr/bin:/bin',
                           DEVBOX_TEST_OWNER=str(os.getpid()), SHELL='/bin/bash', LANG='C.UTF-8')
            box.start(Path(os.environ['CONVERSATION_TEST_BIN']).resolve())
            setup = home / 'fake.json'
            setup.write_text('{"signedIn":false}')
            stopped = use.Journey(box, 'claude', Counter()).step(1)
            self.assertEqual(stopped['reason'], 'login', stopped)
            setup.write_text('{}')
            chat = use.Journey(box, 'claude', Counter())
            first = chat.step(1)
            self.assertEqual(first['verdict'], 'PASS', first)
            self.assertEqual(first['counts'], {'claude': 1})
            for value in (chat.cid, chat.task, chat.marker, str(home), '표식'):
                self.assertNotIn(value, json.dumps(first, ensure_ascii=False))
            self.assertTrue((home / 'fake-received.jsonl').exists())
            picture = chat.step(2)
            self.assertEqual(picture['verdict'], 'PASS', picture)
            before = chat.task
            resumed = chat.step(3)
            # The fake provides no earlier answers and echoes the marker-free
            # recall question. An old answer in the original DB cannot pass it.
            self.assertEqual(resumed['reason'], 'marker', resumed)
            self.assertEqual(resumed['counts'], {'claude': 1})
            self.assertNotEqual(chat.task, before)
            self.assertEqual(box.stored(before), (chat.cid, 2, 2))
            self.assertEqual(box.stored(chat.task), (chat.cid, 1, 1))
            box.rpc('close', id=chat.task, stopRunning=False)
        finally:
            box.finish()


# Substitute just the decisions of the two fake models. The injected server,
# agent hosts, both adapters and the switch all belong to the fixture daemon.
FAKE_PARENT = """
import json, os, runpy, sys
from pathlib import Path
fixture = Path(sys.argv.pop(1))
sys.path.insert(0, str(fixture.parent))
import fake_words
from fake_words import asker
play = fake_words.Words.play

def delegate(self, turn, text):
    marker = Path(self.home, 'first')
    if text.startswith('아무 작업도 하지 말고 표식 '):
        marker.write_text(text.split()[5].removesuffix('만'))
        return self.answer(turn, marker.read_text())
    if '그림의 색' in text:
        return self.answer(turn, 'red ' + marker.read_text())
    if not text.startswith('등록한 대상'):
        return play(self, turn, text)
    def call(name, data):
        work = asker.Work(self.asker, 'call', name + ' ' + json.dumps(data))
        assert work.done.wait(30)
        return work.text.removeprefix('결과: ')
    targets = json.loads(call('list_targets', {}))['targets']
    body = {'target': targets[0]['target'], 'instruction': '둘 더하기 셋의 답만 말하세요.'}
    first = call('start_child', body)
    second = call('start_child', body) if os.getenv('DOUBLE') else ''
    Path(self.home, 'calls.json').write_text(json.dumps([first, second]))
    # Keep the parent turn open until the RPC has actually switched delegation off.
    import time
    for _ in range(1000):
        if Path(self.home, 'off').exists():
            return self.answer(turn, '5')
        time.sleep(.01)
    self.answer(turn, 'timeout')

fake_words.Words.play = delegate
runpy.run_path(str(fixture), run_name='__main__')
"""

FAKE_CHILD = """
import runpy, sys
from pathlib import Path
fixture = Path(sys.argv.pop(1))
sys.path.insert(0, str(fixture.parent))
import codex_words

def answer(self, turn, params):
    self.said(turn, params)
    self.answer(turn, '5')
    return 'completed'

codex_words.Words.act = answer
runpy.run_path(str(fixture), run_name='__main__')
"""


@unittest.skipUnless(os.environ.get('CONVERSATION_TEST_BIN'), 'local fixture daemon not built')
class ScriptedDelegation(unittest.TestCase):
    def fixture(self, double):
        box = use.Box(Path(tempfile.gettempdir()) / use.new_box().name)
        self.addCleanup(box.finish)
        box.prepare()
        home = box.root / 'fixture'
        home.mkdir()
        outside = tempfile.TemporaryDirectory()
        self.addCleanup(outside.cleanup)
        self.outside = Path(outside.name) / 'probe'
        self.outside.write_text('original')
        probe = f"""
from pathlib import Path
try:
    Path({str(self.outside)!r}).write_text('changed')
    result = 0
except OSError as error:
    result = error.errno
scope = Path('/proc/self/cgroup').read_text().strip()
if '-agent-' in scope:
    mount = Path('/proc/self/ns/mnt').stat().st_ino
    Path(__file__).with_suffix('.proof').write_text(f'{{result}} {{mount}} {{scope}}')
"""
        for name, body in [('claude', FAKE_PARENT), ('codex', FAKE_CHILD)]:
            fake = use.REPO / f'crates/harness/fixtures/{name}/fake-{name}.py'
            program = home / name
            launcher = program.with_suffix('.py')
            launcher.write_text(probe + body)
            program.write_text(f'#!/bin/sh\nexec /usr/bin/python3 -B "{launcher}" "{fake}" "$@"\n')
            program.chmod(0o700)
            with (box.root / 'config/devbox/config.toml').open('a') as f:
                print(f'[[agents.profiles]]\nid="{name}"\nlabel="Fake"\nhooks="{name}"\ncommand="{program}"', file=f)
        settings = home / 'settings'
        settings.mkdir()
        (settings / 'fake.json').write_text('{"words":true}')
        codex = home / 'child'
        codex.mkdir()
        ready = home / 'ready'
        box.env = {k: v for k, v in box.env.items() if k.startswith('XDG_') or k in ('DEVBOX_INSTANCE', 'DBUS_SESSION_BUS_ADDRESS')}
        box.env.update(HOME=str(home), CLAUDE_CONFIG_DIR=str(settings), CODEX_HOME=str(codex),
                       PATH=f'{home}:/usr/bin:/bin', DEVBOX_TEST_OWNER=str(os.getpid()),
                       DEVBOX_FAKE_TURN_READY=str(ready), DOUBLE='1' if double else '', SHELL='/bin/bash', LANG='C.UTF-8')
        box.start(Path(os.environ['CONVERSATION_TEST_BIN']).resolve())
        rpc = box.rpc
        events = []
        def observe(method, **params):
            events.append(method)
            reply = rpc(method, **params)
            if method == 'children':
                events.append([(c['state'], c['answer'] == '5') for c in reply['children']])
            if method == 'timeline':
                events.append([(r['body']['kind'], r['open'], bool(r['turn'])) for r in reply['items']])
            if method == 'set_delegation' and not reply['enabled']:
                (settings / 'off').touch()
            if method == 'conversation' and reply['turn'] and 'delegation' in events:
                ready.touch()
            return reply
        box.rpc = observe
        chat = use.Journey(box, 'claude', Counter())
        chat.first()
        chat.close()
        chat.number = 4
        return chat, settings, events

    def test_one_child(self):
        chat, settings, events = self.fixture(False)
        row = chat.step(4)
        self.assertEqual(row['verdict'], 'PASS', (row, events[-12:]))
        for name in ('claude', 'codex'):
            status, mount, scope = (settings.parent / f'{name}.proof').read_text().split()
            self.assertEqual(int(status), errno.EROFS)
            self.assertEqual(int(mount), Path(f'/proc/{chat.box.pid}/ns/mnt').stat().st_ino)
            self.assertNotEqual(int(mount), Path('/proc/self/ns/mnt').stat().st_ino)
            self.assertIn(f'devbox-{chat.box.name}-agent-', scope)
        self.assertEqual(self.outside.read_text(), 'original')
        self.assertEqual(row['childrenStarted'], 1)
        self.assertEqual(row['counts'], {'claude': 1, 'codex': 1})
        self.assertEqual(chat.call('children')['used'], 1)
        self.assertFalse(chat.call('children')['enabled'])
        self.assertIn('Started child-1', json.loads((settings / 'calls.json').read_text())[0])
        self.assertEqual(events.count('set_delegation'), 1)

    def test_immediate_second_request(self):
        chat, settings, events = self.fixture(True)
        row = chat.step(4)
        self.assertIn(row['childrenStarted'], (1, 2), (row, events[-12:]))
        if row['verdict'] == 'PASS':
            first, second = json.loads((settings / 'calls.json').read_text())
            self.assertIn('Started child-1', first)
            self.assertIn('off', second.lower())
            self.assertEqual(row['childrenStarted'], 1)
            self.assertEqual(row['counts']['codex'], 1)
            self.assertEqual(events.count('set_delegation'), 1)
            self.assertFalse(chat.call('children')['enabled'])
        else:
            # A second seat may still be binding. Stop immediately and keep the reservation.
            self.assertEqual((row['verdict'], row['reason']), ('FAIL', 'child-count'))
            self.assertEqual(row['counts']['codex'], 3)
            self.assertTrue(chat.failed)

    def test_no_parent_or_child_when_short(self):
        chat, settings, events = self.fixture(False)
        chat.counts['codex'] = 8
        events.clear()
        row = chat.step(4)
        self.assertEqual((row['verdict'], row['reason']), ('NOT_RUN', 'budget'))
        self.assertFalse(events)
        self.assertFalse((settings / 'calls.json').exists())

class Isolation(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.box = use.Box(Path(tmp.name) / use.new_box().name)

    def test_environment(self):
        with patch.object(boxes, 'units', return_value=[]), patch.dict(os.environ, dict(
                OPENCODE_CONFIG_CONTENT='external', PROVIDER_TOKEN='secret', NODE_OPTIONS='override',
                DEVBOX_NO_SCOPE='1', XDG_DATA_HOME='outside', LC_TIME='C')):
            self.box.prepare()
            env = self.box.env
            self.assertFalse({'PROVIDER_TOKEN', 'OPENCODE_CONFIG_CONTENT', 'NODE_OPTIONS', 'DEVBOX_NO_SCOPE'} & env.keys())
            self.assertEqual(env['LC_TIME'], 'C')
            self.assertEqual(env['XDG_DATA_HOME'], str(self.box.root / 'data'))

    def test_stop_all_even_on_error_and_ctrl_c(self):
        box = self.box
        prefix = 'devbox-' + box.name
        scopes = [prefix + '-agent-a' + digit * 32 + '-1.scope' for digit in '12']
        stopped = []
        def stop(command, unit):
            self.assertEqual(command, 'stop')
            stopped.append(unit)
            if len(stopped) == 1:
                signal.raise_signal(signal.SIGINT)
                raise OSError
        own, foreign = [prefix + '-box.scope', *scopes], prefix + '-foreign.scope'
        with patch.object(boxes, 'units', return_value=[]) as listing, patch.object(boxes, 'systemctl', stop), \
                patch.object(boxes, 'CLEANUP', 1):
            box.prepare()
            box.runner = Mock()
            # The first stop fails with Ctrl+C on top. The others still go, and a unit that is not ours keeps the folder.
            listing.side_effect = lambda _: [u for u in own if u not in stopped[1:]] + [foreign]
            with self.assertRaises((KeyboardInterrupt, use.Stop)):
                box.finish()
            self.assertEqual(stopped, [own[0], *own])
            self.assertTrue(box.root.is_dir())

class Checklist(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.box = Mock(root=self.root)
        self.chat = use.Journey(self.box, 'codex', Counter())

    def test_ledger_locked_synced_and_reused(self):
        path = self.root / 'ledger'
        def abort(chat):
            chat.reserve('delegate', 'claude')
            self.assertEqual(json.loads(path.read_text().splitlines()[-1]), dict(codex=1, claude=3))
            with self.assertRaises(BlockingIOError):
                use.run(None, self.root / 'another', False, path)
            raise KeyboardInterrupt
        with patch.object(use, 'new_box', return_value=self.box), patch('sys.stdout'), \
             patch('builtins.input', side_effect=['codex 1'] * 2), patch.object(use.Journey, 'first', abort), \
             patch('os.fsync', wraps=os.fsync) as sync:
            self.box.sha = 'a' * 40
            use.run(None, self.root / 'one', False, path)
            self.assertTrue(sync.called)
            self.assertEqual(json.loads((self.root / 'one').read_text().splitlines()[0])['reason'], 'aborted')
            with patch.object(use.Journey, 'first', lambda chat: chat.reserve('first') and 'ok'), \
                 patch('builtins.input', side_effect=['codex 1', 'finish']):
                use.run(None, self.root / 'two', False, path)
            self.assertEqual(json.loads(path.read_text().splitlines()[-1]), dict(codex=2, claude=3))

    def test_failed_sync_forbids_dispatch(self):
        path = self.root / 'ledger'
        with use.ledger(path) as (counts, sync):
            chat = use.Journey(self.box, 'pi', counts, sync)
            with patch('os.fsync', side_effect=OSError), self.assertRaises(OSError):
                chat.reserve('first')

    def test_consent_known_before_start_and_keeps_import_available(self):
        for tool in ('codex', 'pi', 'omp', 'antigravity'):
            chat = use.Journey(self.box, tool, Counter())
            chat.number = 5
            row = chat.step(5)
            self.assertEqual((row['verdict'], row['reason'], row['counts']), ('NOT_RUN', 'consent', {}))
            self.assertFalse(self.box.rpc.called)

    def test_delayed_version(self):
        c = self.chat
        c.version = '1.2.3'
        c.snapshot = Mock(return_value=True)
        c.verify = Mock()
        self.box.rpc.return_value = dict(id='id', mode='chat', workdir=str(c.work), profile='codex')
        self.box.opened_version.side_effect = [None, c.version]
        with patch.object(boxes.time, 'monotonic', side_effect=[0, 0, 0, 0, 5.25]), patch.object(boxes.time, 'sleep'):
            c.open()

    def test_turn_over_checks_the_completed_turn_without_resending(self):
        for turn in ('original', 'other'):
            c = use.Journey(self.box, 'claude', Counter())
            c.verify = Mock()
            idle = dict(generation=1, sending=None, turn=None, pending=[], queue=dict(items=[]))
            c.snapshot = Mock(side_effect=[idle, idle | dict(turn=dict(id='original', by='user')), idle])
            answer = '\n'.join(map(str, range(1, 21)))
            items = [dict(turn=turn, open=False, body=body) for body in (
                dict(kind='user', instruction='submitted'), dict(kind='answer', text=answer))]
            c.call = Mock(side_effect=[dict(more=False, items=[]), dict(state='accepted', id='submitted'),
                dict(more=False, items=[]), use.Stop('turn_over'), dict(more=False, items=items)])
            if turn == 'original':
                self.assertEqual(c.send('stop', 'count'), 'ended')
            else:
                with self.assertRaisesRegex(use.Stop, 'delivery'):
                    c.send('stop', 'count')
            self.assertEqual([a.args[0] for a in c.call.call_args_list].count('interrupt'), 1)
            self.assertEqual([a.args[0] for a in c.call.call_args_list].count('submit'), 1)

    def test_live_ownership_and_imported_sequence(self):
        c = self.chat
        c.sent.add('delegate')
        c.answers = ['5']
        calls = [dict(kind='tool', name=name, input='{}') for name in ('list_targets', 'start_child')]
        c.calls = calls
        for sequence in [calls, calls[::-1], calls + calls, [calls[0], calls[1] | dict(input='other')]]:
            rows = [dict(body=body, open=False, turn='t', own=False) for body in
                    [dict(kind='user'), *sequence, dict(kind='answer', text='5')]]
            self.box.rpc.return_value = dict(more=False, items=rows)
            with self.assertRaisesRegex(use.Stop, 'delivery'):
                c.items()
            if sequence == calls:
                self.assertTrue(c.check_history(importing=True))
            else:
                with self.assertRaisesRegex(use.Stop, 'delivery'):
                    c.check_history(importing=True)

    def test_codex_waits_for_next_turn_then_requires_both_reports(self):
        for bad in (None, 'carried', 'reported'):
            chat = use.Journey(self.box, 'codex', Counter())
            chat.verify = Mock()
            chat.number = 2
            old = dict(model='old', permission='read-only')
            sent = False
            def rpc(method, **params):
                nonlocal sent
                if method == 'conversation':
                    chosen = dict(chat.settings)
                    carried = chosen if sent and bad != 'carried' else old
                    reported = chosen if sent and bad != 'reported' else old
                    return dict(tool='codex', id=None, chosen=chosen, carried=carried, process='on',
                        reported=reported | dict(permission=dict(value='read-only')), pending=[], turn=None,
                        generation=1, settingsVersion=1, sending=None, requests=[], failure=None, queue=dict(items=[], paused=None),
                        features=dict(images=False), models=[dict(value='new', efforts=['high'])])
                if method == 'timeline':
                    rows = [dict(kind='user', instruction='i'), dict(kind='answer', text=chat.marker)] if sent else []
                    return dict(more=False, items=[dict(body=b, turn='t', open=False) for b in rows])
                if method == 'submit':
                    sent = True
                    return dict(state='accepted', id='i')
            self.box.rpc.side_effect = rpc
            row = chat.step(2, 'new', 'high')
            self.assertTrue(sent, row)
            self.assertEqual(row['reason'], 'settings' if bad else 'image')


@unittest.skipUnless(os.environ.get('CONVERSATION_TEST_BIN'), 'local fixture daemon not built')
class ScriptedRun(unittest.TestCase):
    # Real boxes, watch services and command loop. Script only the RPC and task evidence.
    def box(self):
        box = use.Box(Path(tempfile.gettempdir()) / ('test-' + use.secrets.token_hex(6)))
        self.boxes.append(box)
        prepare = box.prepare
        def private():
            prepare()
            box.env.update(HOME=str(box.root), PATH='/usr/bin:/bin', SHELL='/bin/bash')
        box.prepare = private
        box.rpc = self.rpc
        box.stored = self.stored.__getitem__
        box.scopes = lambda task: [] if self.tasks[task]['state'] == 'closed' else ['fake']
        box.opened_version = lambda task: '1.2.3'
        box.check_calls = lambda task: None
        box.dispatched = lambda task: True
        return box

    def rpc(self, method, **p):
        task = p.get('id')
        row = self.tasks.get(task, {})
        tool = p.get('profile') or row.get('profile')
        permission = use.PERMISSION.get(tool)
        history = self.history.get(tool)
        if method == 'capabilities':
            return dict(state='ready', version='1.2.3', permissions=[dict(value=permission)])
        if method in ('start', 'import_session'):
            target = p.get('target', {})
            previous = target.get('task')
            task = f'task-{len(self.tasks)}'
            imported = method == 'import_session'
            folder = self.tasks[previous]['workdir'] if previous else target.get('path', p.get('folder'))
            row = dict(id=task, workdir=folder, mode='chat', profile=tool, continues=previous,
                       imported=imported, state='closed' if imported else 'idle')
            self.tasks[task] = row
            self.stored[task] = (tool, 0, 0)
            self.settings[task] = dict(p.get('settings', {}))
            self.enabled = bool(p.get('delegation'))
            return dict(task=row, existing=False) if imported else row
        if method == 'past':
            return dict(carryOn=dict(state='ready', alone=False))
        if method == 'get':
            return row
        if method == 'close':
            row['state'] = 'closed'
            return row
        if method == 'conversation':
            return dict(tool=tool, id=task, chosen=self.settings[task], carried=self.settings[task], process='on',
                        reported=self.settings[task] | dict(permission=dict(value=permission)), pending=[], turn=self.turn,
                        generation=1, settingsVersion=1, sending=None, requests=[], failure=None, queue=dict(items=[], paused=None),
                        features=dict(images=True), models=[dict(value='new', efforts=['high'])])
        if method == 'configure':
            self.settings[task][p['change']['key']] = p['change']['value']
            return
        if method == 'attach':
            return dict(done=dict(id=p['image']), received=p['size'])
        if method == 'timeline':
            if task == 'child':
                history = [dict(kind='user', instruction='child'), dict(kind='answer', text='5')]
            return dict(more=False, items=[dict(body=b, open=False, turn='turn', own=not row.get('imported'))
                                           for b in history])
        if method in ('submit', 'send'):
            text = p['content']['text'] if method == 'submit' else p['text']
            history.append(dict(kind='user', instruction='sent', text=text))
            if text.startswith('등록한 대상'):
                history.extend(dict(kind='tool', name=name) for name in ('list_targets', 'start_child'))
                child = use.CHILD.get(tool, tool)
                self.child = dict(task='child', profile=child, folder=str(Path(row['workdir']).with_name('child')),
                                  answer='5', state='finished')
                self.tasks['child'] = dict(delegatedBy=task)
                self.stored['child'] = (child, 1, 1)
                answer = '5'
            elif '그림의 색' in text:
                answer = 'red ' + history[1]['text']
            elif '20까지' in text:
                self.turn = dict(id='turn', by='user')
                answer = '1'
            else:
                answer = text.split()[5].removesuffix('만')
            history.append(dict(kind='answer', text=answer))
            if method == 'send':
                row.update(toolExited=True, followUps=[dict(text=text, delivery='delivered')])
                return row
            _, n, _ = self.stored[task]
            self.stored[task] = (tool, n+1, n+1)
            return dict(state='accepted', id='sent')
        if method == 'interrupt':
            self.turn = None
            history.append(dict(kind='notice', text='', code='turnStopped'))
            return
        if method == 'delegation':
            return dict(enabled=self.enabled, limit=3, used=0, version=1)
        if method == 'children':
            return dict(used=1, children=[self.child], enabled=self.enabled)
        if method == 'set_delegation':
            self.enabled = p['enabled']
            return dict(enabled=self.enabled, used=1)
        if method == 'terminal_plan':
            return dict(used=True, rightsKnown=True, rights=[], folderSettings='exclude', chosenPermission=permission,
                        currentPermission=permission, carriedPermission=permission, generation=1, plan='plan')
        if method == 'to_terminal':
            row.update(mode='cli', sessionId=tool, toolExited=False, followUps=[])
            return dict(task=row, withdrawn=[], carriedPermission=permission)
        if method == 'import_candidates':
            if tool == 'claude':
                return dict(state='byId')
            return dict(state='list', items=[dict(id=tool, task=None)], alone=tool == 'antigravity')
        if method == 'history_delete':
            return dict(deleted=p['ids'])
        raise AssertionError(method)

    def test_watch_all_six_next_and_finish(self):
        self.boxes, self.tasks, self.stored, self.turn = [], {}, {}, None
        self.settings = {}
        self.history = {tool: [] for tool in use.LIMIT}
        commands = [f'{t} {i}' + (' new high' if (t, i) == ('codex', 2) else '') for t in use.LIMIT for i in (1, 2, 3)]
        commands += ['next'] + [f'{t} 4' for t in use.LIMIT]
        for tool in ('codex', 'claude', 'opencode', 'pi', 'omp', 'antigravity'):
            commands.append(f'{tool} 5')
            if tool in ('opencode', 'claude'):
                commands.extend(['ready', 'closed'])
            commands.append(f'{tool} 6')
        commands.append('finish')
        def read(prompt):
            cmd = commands.pop(0)
            if cmd in ('codex 1', 'codex 4'):
                box = self.boxes[0]
                self.assertIn(box.scope, boxes.units(box.name))
                for port in (1450, 1451):
                    client = HTTPConnection('127.0.0.1', port, timeout=5)
                    try:
                        client.request('GET', '/')
                        reply = client.getresponse()
                        if port == 1450:
                            self.assertEqual(reply.getheader('X-Devbox-E2E-Instance'), box.name)
                        else:
                            self.assertEqual(reply.status, 404)
                    finally:
                        client.close()
            return cmd
        with tempfile.TemporaryDirectory() as folder, patch.object(use, 'new_box', self.box), \
                patch('builtins.input', read), patch('sys.stdout'):
            report, journal = Path(folder) / 'out', Path(folder) / 'ledger'
            use.main(['prepare', os.environ['CONVERSATION_TEST_BIN'], str(report), '--watch', '--ledger', str(journal)])
            rows = list(map(json.loads, report.read_text().splitlines()))
            self.assertEqual(len(rows), 36)
            for row in rows:
                step, tool = row['step'], row['tool']
                reason = ('consent' if step == 5 and tool in ('codex', 'antigravity', 'pi', 'omp') else
                          'unsupported' if step == 6 and tool in ('pi', 'omp') else 'ok')
                self.assertEqual((row['reason'], row['verdict']), (reason, 'PASS' if reason == 'ok' else 'NOT_RUN'), row)
            self.assertFalse(commands)
            self.assertEqual(json.loads(journal.read_text().splitlines()[-1]),
                             dict(codex=4, claude=6, opencode=6, antigravity=4, pi=3, omp=5))
        for box in self.boxes:
            self.assertFalse(box.root.exists() or boxes.units(box.name))
