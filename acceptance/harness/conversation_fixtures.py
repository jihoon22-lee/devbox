"""Only scripted tools. No installed profile, personal home or user unit."""
from collections import Counter
import json
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import conversation_box as boxes
import conversation_use as use


@unittest.skipUnless(os.environ.get('CONVERSATION_TEST_BIN'), 'local fixture daemon not built')
class ScriptedClaude(unittest.TestCase):
    def test_fake_login_then_synthetic_turn(self):
        box = use.Box(Path(tempfile.gettempdir()) / use.new_box().name)
        with patch.object(boxes, 'units', return_value=[]), patch.object(box, 'scopes', side_effect=lambda task:
                [] if box.rpc('get', id=task)['state'] == 'closed' else ['fake']):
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
                box.env = {k: v for k, v in box.env.items() if k.startswith('XDG_') or k == 'DEVBOX_INSTANCE'}
                box.env.update(HOME=str(home), CLAUDE_CONFIG_DIR=str(home), PATH=f'{home}:/usr/bin:/bin', DEVBOX_NO_SCOPE='1',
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
        for name, body in [('claude', FAKE_PARENT), ('codex', FAKE_CHILD)]:
            fake = use.REPO / f'crates/harness/fixtures/{name}/fake-{name}.py'
            program = home / name
            launcher = program.with_suffix('.py')
            launcher.write_text(body)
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
        box.env = {k: v for k, v in box.env.items() if k.startswith('XDG_') or k == 'DEVBOX_INSTANCE'}
        box.env.update(HOME=str(home), CLAUDE_CONFIG_DIR=str(settings), CODEX_HOME=str(codex),
                       PATH=f'{home}:/usr/bin:/bin', DEVBOX_NO_SCOPE='1', DEVBOX_TEST_OWNER=str(os.getpid()),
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
        box.scopes = lambda task: [] if rpc('get', id=task)['state'] == 'closed' else ['fake']
        chat = use.Journey(box, 'claude', Counter())
        chat.first()
        chat.close()
        chat.number = 4
        return chat, settings, events

    def setUp(self):
        units = patch.object(boxes, 'units', return_value=[])
        units.start()
        self.addCleanup(units.stop)

    def test_one_child(self):
        chat, settings, events = self.fixture(False)
        row = chat.step(4)
        self.assertEqual(row['verdict'], 'PASS', (row, events[-12:]))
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
