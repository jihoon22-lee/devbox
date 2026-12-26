"""Only scripted tools. No installed profile, personal home or user unit."""
from collections import Counter
import json
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import Mock, patch

import conversation_use as use


class Checks(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.box = Mock(root=self.root, sha='b' * 40)
        self.counts = Counter()
        self.chat = use.Journey(self.box, 'claude', self.counts)
        self.chat.work.mkdir(parents=True)

    def test_last_credit_before_a_child(self):
        self.counts['codex'] = 10
        self.chat.number = 4
        with self.assertRaisesRegex(use.Stop, 'budget'):
            self.chat.reserve('delegate', 'codex')
        self.assertEqual(self.counts, {'codex': 10})
        self.assertFalse(self.box.rpc.called)

    def test_shared_limit_and_no_second_send(self):
        chat = use.Journey(self.box, 'omp', self.counts)
        chat.number = 5
        self.counts['omp'] = 8
        with self.assertRaisesRegex(use.Stop, 'budget'):
            chat.reserve('delegate', 'omp')
        chat.reserve('terminal')
        self.assertEqual(self.counts['omp'], 9)
        with self.assertRaisesRegex(use.Stop, 'duplicate'):
            chat.reserve('terminal')

    def test_failure_costs_one_and_cannot_be_repeated(self):
        def fails():
            self.chat.reserve('first')
            self.assertEqual(self.counts['claude'], 1)
            raise RuntimeError('someone@example.com /private/account TOKEN')

        self.chat.first = Mock(side_effect=fails)
        row = self.chat.step(1)
        self.assertEqual((row['verdict'], row['counts']), ('FAIL', {'claude': 1}))
        self.assertFalse(any(x in json.dumps(row) for x in ('@', '/private', 'TOKEN')))
        with self.assertRaises(use.Stop):
            self.chat.step(1)
        self.chat.first.assert_called_once()

    def test_login_stops_before_start(self):
        self.box.rpc.return_value = dict(state='signIn', message='private login')
        row = self.chat.step(1)
        self.assertEqual((row['reason'], row['counts']), ('login', {}))
        self.assertEqual(self.box.rpc.call_count, 1)
        self.assertNotIn('private', json.dumps(row))

    def test_too_small_even_though_one_child_would_fit(self):
        for tool, child, used in [('claude', 'codex', 8), ('opencode', 'opencode', 5)]:
            with self.subTest(tool=tool):
                counts = Counter({child: used})
                chat = use.Journey(self.box, tool, counts)
                chat.number = 4
                row = chat.step(4)
                self.assertEqual((row['verdict'], row['reason'], row['counts']), ('NOT_RUN', 'budget', {}))
                self.assertEqual(counts, {child: used})
                self.assertFalse(self.box.rpc.called)
                self.assertFalse(chat.failed)

    def delegated(self, starts, uncertain=False, failure=False):
        chat = self.chat
        chat.number, chat.task = 4, 'parent'
        off = False
        events = []
        folder = str(chat.work.with_name('child'))
        rows = [dict(task=f'c{i}', profile='codex', folder=folder, state='finished', answer='5')
                for i in range(starts)]
        chat.open = Mock()
        chat.verify = Mock()
        chat.snapshot = Mock(return_value=dict(generation=2, turn=None, sending=None, pending=[], queue=dict(items=[])))
        chat.items = Mock(side_effect=[[], [dict(kind='user'), dict(kind='answer', text='5')]])
        def rpc(method, **kw):
            nonlocal off
            events.append(method)
            if method == 'delegation':
                return dict(enabled=True, limit=3, used=0, version=1)
            if method == 'submit':
                if self.counts != {'claude': 1, 'codex': 3}:
                    raise AssertionError('not prepaid')
                if failure:
                    raise RuntimeError('private')
                return dict(state='accepted')
            if method == 'set_delegation':
                if off or kw['enabled'] or kw['generation'] != 2 or kw['version'] != 1:
                    raise AssertionError('wrong switch')
                off = True
                return dict(enabled=False)
            if method == 'children':
                if off and uncertain:
                    raise RuntimeError('unavailable')
                tasks = rows if off else rows[:1]
                return dict(enabled=not off, used=len(tasks), children=tasks, running=0)
            if method == 'get':
                return dict(delegatedBy='parent')
            if method == 'close':
                return dict(state='closed')
            raise AssertionError('unexpected RPC')
        self.box.rpc.side_effect = rpc
        self.box.stored.return_value = ('private', 1, 1)
        row = chat.step(4)
        self.assertTrue(off, events)
        self.assertEqual(events.count('set_delegation'), 1)
        return row, events

    def test_switch_off_and_refund(self):
        row, events = self.delegated(1)
        self.assertEqual((row['verdict'], row['childrenStarted']), ('PASS', 1))
        self.assertEqual(row['counts'], {'claude': 1, 'codex': 1})
        self.assertEqual(events[events.index('children')+1], 'set_delegation')

    def test_second_child_bound_while_switching_off_is_counted(self):
        row, _ = self.delegated(2)
        self.assertEqual((row['verdict'], row['reason'], row['childrenStarted']), ('FAIL', 'child-count', 2))
        self.assertEqual(row['counts'], {'claude': 1, 'codex': 2})

    def test_no_refund_without_proof(self):
        row, _ = self.delegated(1, uncertain=True)
        self.assertEqual(row['verdict'], 'FAIL')
        self.assertEqual(row['counts'], {'claude': 1, 'codex': 3})

    def test_failed_submit_is_charged_but_confirmed_unused_children_are_returned(self):
        row, _ = self.delegated(0, failure=True)
        self.assertEqual(row['verdict'], 'FAIL')
        self.assertEqual(row['counts'], {'claude': 1})
        self.assertEqual(row['childrenStarted'], 0)

    def test_one_eight_and_both_tens_have_room_for_the_terminal(self):
        for profile in ('codex', 'claude', 'opencode'):
            self.counts[profile] = 3
        for profile in ('codex', 'claude', 'opencode'):
            journey = use.Journey(self.box, profile, self.counts)
            journey.number, journey.task = 4, 'parent'
            child = use.CHILD.get(profile, profile)
            before = self.counts.copy()
            journey.open = Mock()
            journey.snapshot = Mock(return_value={'generation': 2})
            item = dict(task='one', state='finished', profile=child, answer='5',
                        folder=str(journey.work.with_name('child')))
            self.box.rpc.side_effect = [
                dict(enabled=True, limit=3, used=0, version=1), dict(children=[item]),
                dict(enabled=False), dict(children=[item], used=1, enabled=False),
                dict(children=[item]), dict(delegatedBy='parent'), dict(state='closed'),
            ]
            self.box.stored.return_value = ('test', 1, 1)
            def submit(action, prompt, watch):
                self.assertEqual(self.counts - before, Counter([profile] + [child] * 3))
                self.assertNotIn('start_child', prompt)
                watch()
                return '5'
            journey.send = submit
            row = journey.step(4)
            self.assertEqual(row['verdict'], 'PASS', row)
            self.assertEqual(row['counts'], Counter([profile, child]))
        for profile in self.counts:
            self.assertGreaterEqual(use.LIMIT[profile] - self.counts[profile], 3)

    def test_explicit_skip_spends_nothing(self):
        self.chat.number = 4
        row = self.chat.step(4, 'skip')
        self.assertEqual((row['verdict'], row['counts'], row['childrenStarted']), ('NOT_RUN', {}, 0))
        self.assertFalse(self.box.rpc.called)

    def test_wrong_folder_existing_id_and_running_terminal(self):
        self.chat.cid = 'private'
        task = dict(id='import', mode='chat', profile='claude', workdir=str(self.chat.work),
                    imported=True, state='closed')
        for why, changed, exists in [('folder', dict(workdir='/wrong'), False),
                                     ('existing', {}, True), ('running', dict(mode='cli'), False)]:
            with self.subTest(why=why), self.assertRaisesRegex(use.Stop, why):
                self.chat.check_import(dict(task=task | changed, existing=exists))

    def test_rejects_changed_permission_trust_and_unanswered_questions(self):
        for why, change in [
            ('permission', dict(reported={'permission': {'value': 'acceptEdits'}})),
            ('permission', dict(chosen={'permission': 'default'})),
            ('trust', dict(queue={'paused': 'trust'})),
            ('question', dict(requests=[1])),
            ('login', dict(failure={'why': {'type': 'signIn'}})),
        ]:
            with self.subTest(why=why), self.assertRaisesRegex(use.Stop, why):
                self.box.rpc.return_value = dict(tool='claude', id=None, failure=None, requests=[], pending=[],
                                                process='on', queue={'paused': None}, reported={}, carried=None,
                                                chosen={'permission': 'plan'}) | change
                self.chat.send('first', 'private')
        self.assertEqual(self.counts, {})
        self.assertFalse(any(c.args[0] == 'submit' for c in self.box.rpc.call_args_list))

    def test_duplicate_delivery_and_unrelated_session(self):
        self.chat.task, self.chat.cid, self.chat.expected = 'task', 'session', 1
        self.box.rpc.return_value = dict(id='task', workdir=str(self.chat.work), profile='claude',
                                         mode='chat', state='idle')
        for why, values in [('delivery', ('session', 2, 2)), ('session', ('other', 1, 1))]:
            self.box.stored.return_value = values
            with self.assertRaisesRegex(use.Stop, why):
                self.chat.verify()

    def test_foreign_unit_and_replaced_folder_are_preserved(self):
        box = use.Box(self.root / 'test-12345678')
        with patch.object(use, 'units', return_value=['foreign']), self.assertRaisesRegex(use.Stop, 'running'):
            box.prepare()
        self.assertFalse(box.root.exists())
        with patch.object(use, 'units', return_value=[]):
            box.prepare()
            box.root.rename(self.root / 'moved')
            box.root.mkdir()
            with self.assertRaisesRegex(use.Stop, 'cleanup'):
                box.finish()
            self.assertTrue(box.root.exists())

    def test_abort_preserves_charge_and_cleans_up(self):
        box = use.Box(self.root / 'test-12345678')
        report = self.root / 'report'
        def abort(chat):
            chat.reserve('first')
            raise KeyboardInterrupt
        box.sha = 'c' * 40
        with patch.object(use, 'new_box', return_value=box), patch.object(use, 'units', return_value=[]), \
                patch.object(box, 'start'), patch.object(use.Journey, 'first', abort), \
                patch('builtins.input', return_value='pi 1'), patch('builtins.print', wraps=print), \
                patch('sys.stdout'):
            use.run(None, report, False)
        self.assertFalse(box.root.exists())
        rows = list(map(json.loads, report.read_text().splitlines()))
        self.assertEqual(len(rows), 36)
        self.assertEqual((rows[0]['verdict'], rows[0]['counts']), ('FAIL', {'pi': 1}))
        self.assertTrue(all(row['verdict'] == 'NOT_RUN' for row in rows[1:]))

    def test_terminal_never_sends_on_a_question_or_an_exhausted_budget(self):
        chat = self.chat
        chat.task, chat.cid, chat.number = 'task', 'session', 5
        chat.sent.add('delegate')
        chat.snapshot, chat.verify = Mock(), Mock()
        task = dict(workdir=str(chat.work), mode='cli', sessionId=chat.cid, state='idle', followUps=[],
                    id=chat.task, profile='claude', toolExited=False)
        plan = dict(used=True, rightsKnown=True, rights=[], chosenPermission='plan', currentPermission='plan',
                    generation=1, plan='private')
        def answer(method, **params):
            if method == 'terminal_plan':
                return plan
            if method == 'to_terminal':
                return dict(task=task, withdrawn=[])
            if method == 'get':
                return task
            self.fail('unexpected call')
        chat.call = answer
        self.counts['claude'] = 10
        for word, why in [('login', 'question'), ('ready', 'budget')]:
            with patch('builtins.input', return_value=word), self.assertRaisesRegex(use.Stop, why):
                chat.terminal()
        self.assertEqual(self.counts['claude'], 10)

    def test_only_own_task_scopes_and_matching_process_start(self):
        box = use.Box(self.root / 'test-12345678')
        name = f'devbox-{box.name}-agent-task-1.scope'
        with patch.object(use, 'units', return_value=[name, name + '.other', name.replace('task', 'different')]):
            self.assertEqual(box.scopes('task'), [name])
        process = Mock(pid=1234)
        process.poll.return_value = None
        box.children.append((process, 'original'))
        with patch.object(use, 'units', return_value=[]), patch.object(use, 'process_start', return_value='reused'), \
                self.assertRaisesRegex(use.Stop, 'cleanup'):
            box.stop()
        process.terminate.assert_not_called()
        process.kill.assert_not_called()

    def test_protect_other_resources(self):
        with patch.object(use, 'units', return_value=[]):
            box = use.Box(self.root / 'test-12345678')
            box.prepare()
            work = use.Journey(box, 'claude', Counter()).work
            self.assertEqual(list(work.iterdir()), [])
            self.assertEqual(list(work.with_name('child').iterdir()), [])
            self.assertEqual(box.root.stat().st_mode & 0o777, 0o700)
            self.assertTrue((box.root / 'red.png').read_bytes().startswith(b'\x89PNG'))
            with self.assertRaises(FileExistsError):
                use.Box(box.root).prepare()
            other = self.root / 'keep'
            other.touch()
            (work / 'link').symlink_to(other)
            box.finish()
            self.assertTrue(other.exists())
            self.assertFalse(box.root.exists())


@unittest.skipUnless(os.environ.get('CONVERSATION_TEST_BIN'), 'local fixture daemon not built')
class ScriptedClaude(unittest.TestCase):
    def test_fake_login_then_synthetic_turn(self):
        box = use.Box(Path(tempfile.gettempdir()) / use.new_box().name)
        with patch.object(use, 'units', return_value=[]), patch.object(box, 'scopes', side_effect=lambda task:
                [] if box.rpc('get', id=task)['state'] == 'closed' else ['fake']):
            try:
                box.prepare()
                home = box.root / 'fake'
                home.mkdir()
                # Private home and an absolute profile. No search for a personal installation.
                fake = use.REPO / 'crates/harness/fixtures/claude/fake-claude.py'
                script = home / 'claude'
                script.write_text(f'#!/bin/sh\nexport CLAUDE_CONFIG_DIR={home}\nexec /usr/bin/python3 -B "{fake}" "$@"\n')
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
                # The fake echoes each prompt. Supply its answer where the user of a real
                # tool would ask it for the colour, leaving the attachment and RPC intact.
                send = chat.send
                def echo(action, text, images=None):
                    self.assertEqual(len(images), 1)
                    return send(action, f'red {chat.marker}', images)
                with patch.object(chat, 'send', side_effect=echo):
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
        units = patch.object(use, 'units', return_value=[])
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
        first, second = json.loads((settings / 'calls.json').read_text())
        self.assertIn('Started child-1', first)
        if row['childrenStarted'] == 1:
            self.assertIn('off', second.lower())
            self.assertEqual(row['verdict'], 'PASS', row)
        else:
            self.assertEqual((row['verdict'], row['reason']), ('FAIL', 'child-count'))
        self.assertEqual(row['counts']['codex'], row['childrenStarted'])
        self.assertEqual(events.count('set_delegation'), 1)
        self.assertFalse(chat.call('children')['enabled'])

    def test_no_parent_or_child_when_short(self):
        chat, settings, events = self.fixture(False)
        chat.counts['codex'] = 8
        events.clear()
        row = chat.step(4)
        self.assertEqual((row['verdict'], row['reason']), ('NOT_RUN', 'budget'))
        self.assertFalse(events)
        self.assertFalse((settings / 'calls.json').exists())
