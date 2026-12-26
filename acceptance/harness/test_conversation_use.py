"""Only scripted tools. No installed profile, personal home or user unit."""
from collections import Counter
import json
import os
import sqlite3
from pathlib import Path
import tempfile
import unittest
from unittest.mock import Mock, patch

import conversation_box as boxes
import conversation_use as use
from conversation_fixtures import ScriptedClaude, ScriptedDelegation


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

    def delegated(self, starts, uncertain=False, failure=False, queued=False):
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
                return dict(id='i', state='accepted')
            if method == 'timeline':
                return timeline(USER, answer('5')) if chat.expected else timeline()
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
        if queued:
            rows[0]['state'] = 'preparing'
            def stored(task):
                if events.count('children') < 3:
                    return None, 0, 1
                if events.count('children') >= 4:
                    rows[0]['state'] = 'finished'
                return 'private', 1, 1
            self.box.stored.side_effect = stored
            self.box.dispatched.side_effect = [False, True]
        row = chat.step(4)
        self.assertEqual((off, events.count('set_delegation')), (not failure, int(not failure)))
        return row, events

    def test_parent_finished_before_child_dispatch(self):
        row, events = self.delegated(1, queued=True)
        self.assertEqual(row['verdict'], 'PASS')
        self.assertEqual(events[:events.index('set_delegation')].count('children'), 4)

    def test_switch_off_and_refund(self):
        row, events = self.delegated(1)
        self.assertEqual((row['verdict'], row['childrenStarted']), ('PASS', 1))
        self.assertEqual(row['counts'], {'claude': 1, 'codex': 1})
        self.assertEqual(events[events.index('children')+1], 'set_delegation')

    def test_second_child_bound_while_switching_off_is_counted(self):
        row, _ = self.delegated(2)
        self.assertEqual((row['verdict'], row['reason'], row['childrenStarted']), ('FAIL', 'child-count', 2))
        self.assertEqual(row['counts'], {'claude': 1, 'codex': 3})

    def test_no_refund_without_proof(self):
        row, _ = self.delegated(1, uncertain=True)
        self.assertEqual(row['verdict'], 'FAIL')
        self.assertEqual(row['counts'], {'claude': 1, 'codex': 3})

    def test_failed_submit_keeps_all_reservations(self):
        row, _ = self.delegated(0, failure=True)
        self.assertEqual(row['verdict'], 'FAIL')
        self.assertEqual(row['counts'], {'claude': 1, 'codex': 3})
        self.assertIsNone(row['childrenStarted'])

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
            disabled = dict(children=[item], used=1, enabled=False)
            self.box.rpc.side_effect = [
                timeline(), dict(enabled=True, limit=3, used=0, version=1), dict(children=[item], used=1),
                dict(enabled=False), disabled, timeline(USER, answer('5')), disabled, timeline(USER, answer('5')),
                dict(delegatedBy='parent'), dict(state='closed'),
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
        with patch.object(boxes, 'units', return_value=['foreign']), self.assertRaisesRegex(use.Stop, 'running'):
            box.prepare()
        self.assertFalse(box.root.exists())
        with patch.object(boxes, 'units', return_value=[]):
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
        with patch.object(use, 'new_box', return_value=box), patch.object(boxes, 'units', return_value=[]), \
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
                    folderSettings='allow', carriedPermission='plan', generation=1, plan='private')
        def answer(method, **params):
            if method == 'timeline':
                return timeline()
            if method == 'terminal_plan':
                return plan
            if method == 'to_terminal':
                return dict(task=task, withdrawn=[], carriedPermission='plan')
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
        with patch.object(boxes, 'units', return_value=[name, name + '.other', name.replace('task', 'different')]):
            self.assertEqual(box.scopes('task'), [name])
        process = Mock(pid=1234)
        process.poll.return_value = None
        box.children.append((process, 'original'))
        with patch.object(boxes, 'units', return_value=[]), patch.object(boxes, 'process_start', return_value='reused'), \
                self.assertRaisesRegex(use.Stop, 'cleanup'):
            box.stop()
        process.terminate.assert_not_called()
        process.kill.assert_not_called()

    def test_protect_other_resources(self):
        with patch.object(boxes, 'units', return_value=[]):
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

def timeline(*items):
    return dict(more=False, items=[dict(turn='t', open=False, body=body) for body in items])


def answer(text, **kwargs):
    return dict(kind='answer', text=text, **kwargs)


USER = dict(kind='user', instruction='i', text='test')
RETRY = dict(kind='notice', code='retrying', text='private (2/3)')


class Guards(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.box = Mock(root=self.root, sha='b' * 40)
        self.chat = c = use.Journey(self.box, 'claude', Counter())
        c.task = 'p'
        c.work.mkdir(parents=True)
        self.idle = dict(generation=2, turn=None, sending=None, pending=[], queue=dict(items=[]),
                         features=dict(images=True))
        self.plan = dict(used=True, rightsKnown=True, rights=[], chosenPermission='plan', currentPermission='plan',
                         carriedPermission='plan', folderSettings='exclude', generation=2, plan='private')

    def test_refuse_before_any_terminal_move(self):
        c = self.chat
        c.sent.add('delegate')
        c.snapshot, c.verify = Mock(), Mock()
        for reason, field, value in [
            ('trust', 'folderSettings', 'confirm'), ('trust', 'folderSettings', 'unknown'),
            ('trust', 'folderSettings', None), ('permission', 'carriedPermission', None),
            ('permission', 'currentPermission', None), ('permission', 'uncarriedPermission', 'plan'),
        ]:
            plan = self.plan | {field: value}
            if value is None:
                del plan[field]
            if field == 'carriedPermission':
                plan['uncarriedPermission'] = 'plan'
            with self.subTest(field=field, value=value):
                def read(method, **kw):
                    if method == 'timeline':
                        return timeline()
                    self.assertEqual(method, 'terminal_plan')
                    return plan
                c.call = Mock(side_effect=read)
                with self.assertRaisesRegex(use.Stop, reason):
                    c.terminal()
                self.assertNotIn('to_terminal', [x.args[0] for x in c.call.call_args_list])

    def test_snapshot_requires_both_permission_reports(self):
        for carried, reported in [(None, {'permission': {'value': 'plan'}}), ({}, {'permission': {'value': 'plan'}}),
                                  ({'permission': 'plan'}, {})]:
            self.box.rpc.return_value = self.idle | dict(tool='claude', id='p', process='on', requests=[],
                failure=None, chosen=self.chat.settings, carried=carried, reported=reported, queue={'paused': None, 'items': []})
            with self.subTest(carried=carried), self.assertRaisesRegex(use.Stop, 'permission'):
                self.chat.snapshot()

    def test_unknown_queued_delivery_stops_immediately(self):
        for pause, items in [('unknown', []), (None, [dict(state='unknown')])]:
            self.box.rpc.return_value = self.idle | dict(tool='claude', id='p', process='on', requests=[],
                failure=None, chosen=self.chat.settings, carried=self.chat.settings, reported={'permission': {'value': 'plan'}},
                queue=dict(paused=pause, items=items))
            with self.subTest(pause=pause), self.assertRaisesRegex(use.Stop, 'delivery'):
                self.chat.snapshot(False)

    def test_changed_history_before_close_cannot_lead_to_recall(self):
        c = self.chat
        c.snapshot, c.verify, c.close, c.open = Mock(), Mock(), Mock(), Mock()
        self.box.rpc.side_effect = [timeline(answer('late', questions=[{}])), timeline()]
        with self.assertRaisesRegex(use.Stop, 'question'):
            c.resume()
        c.open.assert_not_called()

    def test_no_marker_plus_question_or_wrong_colour(self):
        c = self.chat
        c.open, c.snapshot, c.verify = Mock(), Mock(return_value=self.idle), Mock()
        self.box.rpc.return_value = dict(state='ready', version='1.2.3', permissions=[dict(value='plan')])
        c.send = Mock(return_value=c.marker + ' permission?')
        with self.subTest(case='marker'), self.assertRaisesRegex(use.Stop, 'marker'):
            c.first()
        (self.root / 'red.png').write_bytes(b'red')
        c.call = lambda method, **p: dict(done=dict(id=p['image']), received=3)
        for prefix in ('not red', 'blue red', 'red\n', '빨간색 아닌 파랑'):
            c.send.return_value = prefix + ' ' + c.marker
            with self.subTest(prefix=prefix), self.assertRaisesRegex(use.Stop, 'image'):
                c.picture()

    def test_unexpected_history_before_send(self):
        c = self.chat
        c.snapshot, c.verify = Mock(return_value=self.idle), Mock()
        for bad in (answer('test', questions=[{}]), answer('surprise'), dict(kind='request', state='closed'),
                    dict(kind='command'), dict(kind='tool', name='start_child'), dict(kind='files')):
            with self.subTest(bad=bad):
                def read(method, **kw):
                    self.assertEqual(method, 'timeline')
                    return timeline(bad)
                c.call = Mock(side_effect=read)
                with self.assertRaises(use.Stop):
                    c.send('first', 'test')
                self.assertNotIn('submit', [x.args[0] for x in c.call.call_args_list])

    def test_only_one_answer_to_the_submitted_turn(self):
        for case in ('two', 'turn', 'question', 'instruction'):
            c = use.Journey(self.box, 'claude', Counter())
            c.snapshot, c.verify = Mock(return_value=self.idle), Mock()
            page = timeline(USER, answer('test'))
            if case == 'two':
                page = timeline(USER, answer('wrong'), answer('test'))
            if case == 'turn':
                page['items'][-1]['turn'] = 'other'
            if case == 'question':
                page['items'][-1]['body']['questions'] = [{}]
            if case == 'instruction':
                page['items'][0]['body'] = USER | dict(instruction='other')
            c.call = Mock(side_effect=[timeline(), dict(id='i', state='accepted'), page])
            with self.subTest(case=case), self.assertRaises(use.Stop):
                c.send('first', 'test')

    def test_open_requires_its_own_version_even_on_next(self):
        c = self.chat
        c.version = '1.2.3'
        c.verify, c.snapshot = Mock(), Mock(return_value=self.idle)
        task = dict(id='new', workdir=str(c.work), profile='claude', mode='chat')
        self.box.scopes.return_value = []
        for version in ('1.2.4', None):
            self.box.opened_version.return_value = version
            self.box.rpc.side_effect = [dict(carryOn=dict(state='ready', alone=False)), task | dict(continues=c.task),
                                         timeline()]
            with self.subTest(version=version), self.assertRaisesRegex(use.Stop, 'version'):
                c.open(True)

    def test_incomplete_and_contradictory_replays_never_prompt(self):
        c = self.chat
        c.answers = [c.marker, 'red ' + c.marker]
        c.snapshot, c.verify, c.close, c.open = Mock(), Mock(), Mock(), Mock()
        c.send = Mock(return_value=c.marker)
        for history in ([answer(c.marker)], [answer('other')], [USER], [answer(c.marker), answer(c.marker)],
                        [USER, answer(c.marker), USER, answer(c.answers[1]), USER]):
            self.box.rpc.side_effect = [timeline(), timeline(*history)]
            with self.subTest(history=history), self.assertRaisesRegex(use.Stop, 'marker'):
                c.resume()
        c.send.assert_not_called()

    def test_import_requires_tail_after_terminal_even_when_cut(self):
        c = self.chat
        c.second, c.answers = 'last', ['first', 'last', '1\n2']
        c.stop_text, c.stop_answers = 'count', ['1\n2']
        for cut in ([], [dict(kind='notice', code='importCut', text='')]):
            self.box.rpc.return_value = timeline(*cut, answer('first'), answer('last'))
            with self.subTest(cut=cut), self.assertRaisesRegex(use.Stop, 'marker'):
                c.check_history(importing=True)
        self.box.rpc.return_value = timeline(*cut, answer('last'), USER | dict(text='count'), answer('1\n2'))
        c.check_history(importing=True)

    def test_import_rejects_a_repeated_stop_instruction(self):
        c = self.chat
        c.answers, c.stop_text, c.stop_answers = ['last'], 'count', []
        stop = USER | dict(text='count')
        self.box.rpc.return_value = timeline(USER, answer('last'), stop, stop)
        with self.assertRaisesRegex(use.Stop, 'marker'):
            c.check_history(importing=True)

    def test_checkout_is_not_a_verified_build_receipt(self):
        self.chat.first = Mock()
        row = self.chat.step(1)
        self.assertFalse(row['sourceVerified'])
        self.assertEqual(row['source'], self.box.sha)

    def run_until_failure(self, step):
        c = self.chat
        c.number = step
        report = self.root / f'report-{id(c)}'
        commands = (['next'] if step == 4 else []) + [f'claude {step}', 'finish']
        journey = use.Journey
        with patch.object(use, 'new_box', return_value=self.box), patch('sys.stdout'), \
             patch.object(use, 'Journey', side_effect=lambda b, k, n: c if k == c.tool else journey(b, k, n)), \
             patch('builtins.input', side_effect=commands) as read:
            use.run(None, report, False)
        self.box.finish.assert_called_once()
        rows = list(map(json.loads, report.read_text().splitlines()))
        self.assertEqual(rows[0]['verdict'], 'FAIL', rows[0])
        self.assertEqual(read.call_count, len(commands) - 1)
        self.assertTrue(all(r['verdict'] == 'NOT_RUN' for r in rows[1:]))
        self.assertTrue(all(r['sourceVerified'] is False for r in rows))
        return rows[0]

    def test_live_retry_charged_before_next_poll_and_finishes(self):
        c = self.chat
        c.first = lambda: c.send('first', 'test')
        c.verify = Mock()
        c.snapshot = Mock(side_effect=[self.idle, self.idle | dict(turn=dict(id='t', by='user'))])
        c.call = Mock(side_effect=[timeline(), dict(id='i', state='accepted'), timeline(USER, RETRY)])
        row = self.run_until_failure(1)
        self.assertEqual(row['counts'], dict(claude=3))
        self.assertNotIn('private', json.dumps(row))

    def test_timeout_and_uncertain_delivery_finish(self):
        for failure in (use.Stop('timeout'), dict(state='unknown')):
            with self.subTest(failure=failure):
                self.box.reset_mock()
                c = self.chat = use.Journey(self.box, 'claude', Counter())
                c.first = lambda: c.send('first', 'test')
                c.verify, c.snapshot = Mock(), Mock(return_value=self.idle)
                c.call = Mock(side_effect=[timeline(), failure])
                row = self.run_until_failure(1)
                self.assertEqual(row['counts'], dict(claude=1))

    def delegation_fault(self, fault):
        c = self.chat
        c.open, c.verify, c.snapshot = Mock(), Mock(), Mock(return_value=self.idle)
        now = 0
        off = False
        child = dict(task='one', profile='codex', folder=str(c.work.with_name('child')), state='finished', answer='5')
        if fault == 'pending-send':
            box = use.Box(self.root / 'test-12345678')
            box.db = self.root / 'calls.db'
            with sqlite3.connect(box.db) as db:
                db.execute('CREATE TABLE agents_calls(parent TEXT, state TEXT, body TEXT)')
                db.execute('INSERT INTO agents_calls VALUES(?,?,?)', ('p', 'asked', json.dumps(dict(name='send_child'))))
            db.close()
            self.box.check_calls = box.check_calls
        if fault == 'child-retry':
            child['state'] = 'running'
        def rpc(method, **kw):
            nonlocal now, off
            if method == 'delegation':
                return dict(enabled=True, limit=3, used=0, version=1)
            if method == 'timeline':
                if kw['id'] == 'one':
                    return timeline(USER, RETRY if fault == 'child-retry' else answer('5'))
                if not c.expected:
                    return timeline()
                extra = [dict(kind='tool', name='send_child')] if fault == 'send_child' else []
                return timeline(USER, *extra, answer('5'))
            if method == 'submit':
                return dict(id='i', state='accepted')
            if method == 'children':
                if fault == 'stall':
                    now += 6
                tasks = [child, child | dict(task='two')] if fault == 'second' and off else [child]
                return dict(enabled=not off, used=len(tasks), children=tasks)
            if method == 'set_delegation':
                off = True
                if fault == 'late':
                    now += 6
                if fault == 'failed':
                    raise use.Stop('rpc')
                return dict(enabled=False)
            return dict(state='closed', delegatedBy='p')
        self.box.rpc.side_effect = rpc
        self.box.stored.return_value = ('private', 1, 1)
        with patch.object(use.time, 'monotonic', side_effect=lambda: now):
            row = self.run_until_failure(4)
        self.assertEqual(row['counts']['claude'], 1)
        if fault in ('late', 'stall'):
            self.assertEqual(self.box.rpc.call_args.args[0], 'children' if fault == 'stall' else 'set_delegation')
        return row

    def test_failed_off_finishes(self):
        self.assertEqual(self.delegation_fault('failed')['reason'], 'rpc')

    def test_late_off_finishes(self):
        self.assertEqual(self.delegation_fault('late')['reason'], 'timeout')

    def test_stalled_poll_finishes(self):
        self.assertEqual(self.delegation_fault('stall')['reason'], 'timeout')

    def test_send_child_finishes(self):
        self.assertEqual(self.delegation_fault('send_child')['reason'], 'child-count')

    def test_pending_send_child_before_timeline_finishes(self):
        self.assertEqual(self.delegation_fault('pending-send')['reason'], 'child-count')

    def test_second_start_finishes(self):
        self.assertEqual(self.delegation_fault('second')['reason'], 'child-count')

    def test_child_retry_charged_and_finishes(self):
        row = self.delegation_fault('child-retry')
        self.assertEqual((row['reason'], row['counts']['codex']), ('retry', 4))
