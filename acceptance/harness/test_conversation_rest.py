"""Only scripted conversations and a temporary private database."""
from contextlib import closing
import json
from pathlib import Path
import sqlite3
import tempfile
import unittest
from unittest.mock import Mock, patch

import conversation_fixtures as fixtures
import conversation_use as use


class Rest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.box = Mock(root=self.root, sha='a' * 40, db=self.root / 'private.db')
        self.config = self.root / 'config/devbox/config.toml'
        self.config.parent.mkdir(parents=True)
        self.config.write_text('[projects]\nroots=[]\n')
        (self.root / 'red.png').write_bytes(b'image')
        (self.root / 'codex/work').mkdir(parents=True)
        with closing(sqlite3.connect(self.box.db)) as db:
            db.execute('CREATE TABLE agents_chats(id TEXT, body TEXT)')
            db.execute('INSERT INTO agents_chats VALUES(?,?)', ('task-2', '{"idleStopped":true}'))
            db.commit()
        self.fixture = fake = fixtures.ScriptedRun()
        fake.tasks, fake.stored, fake.settings, fake.turn = {}, {}, {}, None
        fake.history = {'codex': []}
        self.box.rpc.side_effect = self.rpc
        self.box.stored.side_effect = fake.stored.__getitem__
        self.box.opened_version.return_value = '1.2.3'
        self.box.scopes.side_effect = self.scopes
        self.waiting = self.sent = 0
        self.problem = None
        self.ledger = self.root / 'ledger'
        self.report = self.root / 'report'

    def scopes(self, task):
        if self.fixture.tasks[task]['state'] == 'closed':
            return []
        if task == 'task-2' and self.waiting > 1 and not self.sent and self.problem != 'scope':
            return []
        return ['active']

    def rpc(self, method, **params):
        task = params.get('id')
        result = self.fixture.rpc(method, **params)
        if task != 'task-2':
            return result
        if method == 'conversation':
            if not self.sent:
                self.waiting += 1
                if self.waiting > 1:
                    if self.problem == 'question':
                        result['requests'] = [1]
                    elif self.problem == 'failure':
                        result['failure'] = {'type': 'lost'}
                    elif self.problem != 'awake':
                        result['process'] = 'off'
            elif self.waking:
                result['process'] = self.waking.pop(0)
            elif self.problem == 'settings':
                result['chosen'] = dict(permission='wide')
        if method == 'submit':
            self.sent += 1
            self.prepaid = json.loads(self.ledger.read_text().splitlines()[-1])
            self.prompt = params['content']['text']
            self.waking = ['off', 'starting']
            self.fixture.history['codex'][-1]['text'] = 'wrong' if self.problem == 'marker' else self.marker
            if self.problem == 'session':
                self.fixture.stored[task] = ('other', 1, 1)
            if self.problem == 'delivery':
                self.fixture.stored[task] = ('codex', 2, 1)
        return result

    def play(self, commands=('next', 'codex rest', 'codex 4', 'finish')):
        def read(prompt):
            command = next(inputs)
            if command == 'next':
                self.marker = self.fixture.history['codex'][1]['text']
            return command
        inputs = iter(['codex 1', 'codex 2', 'codex 3', *commands])
        with patch.object(use, 'new_box', return_value=self.box), patch('sys.stdout'), patch('builtins.input', read):
            use.run(None, self.report, False, self.ledger)
        return [json.loads(line) for line in self.report.read_text().splitlines()]

    def test_one_wake_before_four(self):
        rows = self.play()
        row = rows[3]
        self.assertEqual((row['step'], row['verdict'], row['counts']), ('rest', 'PASS', {'codex': 1}))
        self.assertEqual((rows[4]['step'], rows[4]['reason']), (4, 'single-child-unenforced'))
        self.assertEqual((self.sent, self.prepaid), (1, {'codex': 3}))
        self.assertNotIn(self.marker, self.prompt)
        self.assertNotIn(self.marker, json.dumps(rows))
        self.assertEqual(self.fixture.tasks['task-2']['state'], 'closed')
        for key in ('openMs', 'answerMs'):
            self.assertGreaterEqual(row[key], 0)
            self.assertTrue(all(key not in r for r in rows if r['step'] != 'rest'))
        self.assertEqual(self.config.read_text().count('[conversations]\nidle_stop_minutes = 1'), 1)

    def test_only_once(self):
        with self.assertRaisesRegex(use.Stop, 'duplicate'):
            self.play(['next', 'codex rest', 'codex rest'])
        self.assertEqual(self.sent, 1)
        self.assertEqual(len(self.fixture.tasks), 3)

    def test_before_next(self):
        with self.assertRaises(use.Stop):
            self.play(['codex rest'])
        self.assertEqual(self.sent, 0)
        self.assertNotIn('[conversations]', self.config.read_text())

    def test_budget_exhausted(self):
        self.ledger.write_text('{"codex":8}\n')
        row = self.play()[3]
        self.assertEqual((row['verdict'], row['reason'], row['counts']), ('FAIL', 'budget', {}))
        self.assertEqual(self.sent, 0)

    def check_failure(self, problem, reason, sent):
        self.problem = problem
        row = self.play()[3]
        self.assertEqual((row['verdict'], row['reason'], self.sent), ('FAIL', reason, sent), row)

    def test_never_off(self):
        with patch('conversation_rest.LIMIT_SECONDS', .05):
            self.check_failure('awake', 'timeout', 0)

    def test_scope_survives(self):
        with patch('conversation_rest.LIMIT_SECONDS', .05):
            self.check_failure('scope', 'timeout', 0)

    def test_off_without_idle_stop(self):
        with closing(sqlite3.connect(self.box.db)) as db:
            db.execute("UPDATE agents_chats SET body='{}'")
            db.commit()
        with patch('conversation_rest.LIMIT_SECONDS', .05):
            self.check_failure(None, 'timeout', 0)

    def test_open_request(self):
        self.check_failure('question', 'question', 0)

    def test_failure_while_waiting(self):
        self.check_failure('failure', 'failure', 0)

    def test_wrong_marker(self):
        self.check_failure('marker', 'marker', 1)

    def test_different_conversation(self):
        self.check_failure('session', 'session', 1)

    def test_delivery_counted_twice(self):
        self.check_failure('delivery', 'delivery', 1)

    def test_changed_settings(self):
        self.check_failure('settings', 'permission', 1)
