"""WSL conversation checklist. See conversation_use.md. Explicit interactive use only."""
from collections import Counter
from contextlib import suppress
import argparse, base64, hashlib, json, os
from pathlib import Path
import re, secrets, signal
import sys, time, uuid

from conversation_rest import configure_rest, poll_deadline, rest
from conversation_words import body, delegation_call, of_the_tool, replies, says_five, shape, turn_replies
from conversation_box import Box, LIMIT, REPO, Stop, ledger, require, units, until, work_folder

PERMISSION = dict(zip(LIMIT, ('read-only', 'plan', 'ask', 'plan', 'unasked', 'always-ask')))
CHILD = dict(codex='claude', claude='codex', pi='omp')
CONSENT = ('codex', 'antigravity', 'pi', 'omp')
METHOD = dict(zip(LIMIT, ('app-server', 'stream-json', 'acp', 'acp', 'rpc', 'rpc')))
REASONS = set(('ok budget duplicate login trust permission question settings folder tool session '
               'running existing delivery marker image timeout rpc failure child-count unsupported '
               'consent ended skipped aborted cleanup version retry').split())

class Journey:
    def __init__(self, box, tool, counts, sync=lambda: None):
        self.sync, self.calls, self.changing = sync, [], False
        self.box, self.tool, self.counts = box, tool, counts
        self.work = work_folder(box.root, tool)
        self.answers, self.visible = [], []
        # Kinds and lengths of what a delegation showed, never the words.
        self.shape = {}
        self.stop_text, self.stop_answers = None, []
        self.settings = dict(permission=PERMISSION[tool])
        self.marker = secrets.token_hex(6)
        self.sent, self.number, self.expected = set(), 1, 0
        self.version = self.task = self.cid = None
        self.started, self.failed = 0, False

    def reserve(self, action, child=None, optional=False):
        require(action not in self.sent, 'duplicate')
        cost = Counter([self.tool] + ([child] * 3 if child else []))
        if any(self.counts[k] + n > LIMIT[k] for k, n in cost.items()):
            require(optional, 'budget')
            return False
        self.sent.add(action)
        self.counts.update(cost)
        self.sync()
        return True

    def step(self, number, *settings, after_next=False):
        resting = number == 'rest'
        if resting:
            require(after_next and self.number == 4 and not settings and 'rest' not in self.sent, 'duplicate')
        else:
            require(self.number == number and number in range(1, 8 if self.tool in CONSENT else 7), 'duplicate')
        require(not self.failed, 'duplicate')
        times = dict(openMs=None, answerMs=None) if resting else {}
        before, start = self.counts.copy(), time.monotonic()
        try:
            if resting:
                rest(self, times)
                reason = 'ok'
            else:
                action = (self.first, self.picture, self.resume, self.delegate, self.terminal, self.take, self.halt)[number-1]
                reason = action(*settings) or 'ok'
            require(reason in REASONS, 'failure')
            verdict = 'PASS' if reason == 'ok' else 'NOT_RUN'
        except (KeyboardInterrupt, SystemExit, EOFError):
            self.failed = True
            verdict, reason = 'FAIL', 'aborted'
        except Exception as error:
            self.failed = True
            verdict = 'FAIL'
            reason = str(error) if isinstance(error, Stop) and str(error) in REASONS else 'failure'
        if not resting:
            self.number += 1
        peak = None
        if isinstance(self.box, Box) and self.box.runner and self.box.runner.poll() is None:
            with suppress(OSError, TypeError):
                status = Path(f'/proc/{self.box.pid}/status').read_text()
                peak = int(re.search(r'VmHWM:\s+(\d+)', status)[1])
        return dict(source=self.box.sha, sourceVerified=False, tool=self.tool, version=self.version, connection=METHOD[self.tool],
                    step=number, counts=dict(self.counts - before), modelCalls=None,
                    childrenStarted=self.started if number == 4 else None, shape=self.shape if number == 4 else None,
                    verdict=verdict, reason=reason, daemonPeakKiB=peak, ms=round((time.monotonic() - start) * 1000), **times)

    def call(self, method, **params):
        return self.box.rpc(method, id=self.task, **params)

    def check_task(self, task, mode='chat'):
        require(task['workdir'] == str(self.work) and not self.work.is_symlink(), 'folder')
        require(task['profile'] == self.tool, 'tool')
        require(task['mode'] == mode, 'running')
        require(task['id'] == self.task, 'session')
        return task

    def snapshot(self, ready=True, allow_off=False):
        chat = self.call('conversation')
        require(chat['tool'] == self.tool and chat['id'] == self.task, 'tool')
        why = (chat['failure'] or {}).get('why', {}).get('type')
        require(why != 'signIn', 'login')
        require(why != 'folderFiles' and chat['queue']['paused'] != 'trust', 'trust')
        off = allow_off and chat['process'] == 'off'
        require(not chat['failure'] and (off or chat['process'] in ('starting', 'on')), 'failure')
        require(not chat['requests'], 'question')
        require(not any(p['state'] in ('refused', 'confirm') for p in chat['pending']), 'settings')
        if chat['process'] == 'starting':
            return None
        chosen, reported = chat['chosen'], chat['reported']
        permission = self.settings['permission']
        require(chosen.get('permission') == permission and
                (reported.get('permission') or {}).get('value') == permission and
                (chat['carried'] or {}).get('permission') == permission, 'permission')
        require(chat['queue']['paused'] != 'unknown' and all(
            row['state'] in ('queued', 'sending', 'accepted') for row in chat['queue']['items']), 'delivery')
        if ready and (chat['turn'] or chat['sending'] is not None or chat['queue']['items']):
            return None
        require(chosen == self.settings, 'settings')
        if not self.changing and not (chat['pending'] or chat['turn'] or chat['queue']['items']
                                      or chat['sending'] is not None):
            for key in ('model', 'effort'):
                if key in chosen:
                    require(reported.get(key) == chosen[key] == chat['carried'].get(key), 'settings')
        return chat

    def verify(self, resting=False):
        task = self.check_task(self.call('get'))
        require(task['state'] not in ('waiting', 'failed', 'closed'), 'question')
        cid, sent, rows = self.box.stored(self.task)
        require(sent == rows == self.expected, 'delivery')
        if cid and self.cid is None:
            self.cid = cid
        require(cid == self.cid and (cid or not self.expected), 'session')
        require(bool(self.box.scopes(self.task)) != resting, 'running')

    def items(self, child_task=None, importing=False):
        page = (self.box.rpc('timeline', id=child_task, limit=100) if child_task else self.call('timeline', limit=100))
        require(not page['more'], 'delivery')
        if 'delegate' in self.sent and not importing:
            self.shape['child' if child_task else 'parent'] = shape(page['items'])
        rows = []
        for row in page['items']:
            item = row['body']
            kind, code = item['kind'], item.get('code')
            if code == 'retrying':
                receiver = CHILD.get(self.tool, self.tool) if child_task else self.tool
                attempt = re.search(r'\((\d{1,10})/\d+\)$', item['text']) if receiver == 'claude' else None
                self.counts[receiver] += max(1, int(attempt[1]) if attempt else 1)
                self.sync()
                raise Stop('retry')
            require(not item.get('questions') and kind != 'request', 'question')
            if kind == 'tool':
                require(item['name'] not in ('send_child', 'devbox_send_child'), 'child-count')
                require(not child_task and 'delegate' in self.sent and
                        delegation_call(item['name'], importing or row.get('own')), 'delivery')
            else:
                require(kind in ('answer', 'user', 'thinking', 'notice'), 'delivery')
            require(item.get('level') != 'error' and code not in (
                'turnFailed', 'requestLost', 'unknownRequest', 'outputLost', 'importUnreadable', 'startedByTool'), 'failure')
            if kind in ('answer', 'notice'):
                require(not re.search(r'sign ?in|log ?in|/login|로그인|인증 필요', item['text'], re.I), 'login')
                require(not re.search(r'trust this|폴더를 신뢰', item['text'], re.I), 'trust')
            rows.append(dict(item, turn=row['turn'], open=row['open']))
        return rows

    def check_history(self, importing=False):
        rows = self.items(importing=importing)
        if not importing and all(of_the_tool(r) for r in rows):
            return False
        answers = replies(rows)
        cut = rows and rows[0].get('code') == 'importCut'
        expected = self.answers[-len(answers):] if importing and cut else self.answers
        require(answers and answers == expected and not any(r['open'] for r in rows), 'marker')
        # Some tools replay only answers. Where user rows exist, check their order too.
        dialogue = [r for r in rows if r['kind'] in ('user', 'answer')]
        if importing:
            calls = [r for r in rows if r['kind'] == 'tool']
            if calls:
                expected_calls = self.calls[-len(calls):] if cut else self.calls
                require([body(r) for r in calls] == expected_calls, 'delivery')
        if importing and self.stop_text:
            require(dialogue and len(dialogue) > len(self.stop_answers), 'marker')
            last = dialogue[-1-len(self.stop_answers)]
            require(last['kind'] == 'user' and last['text'] == self.stop_text, 'marker')
            if not self.stop_answers:
                dialogue.pop()
        if any(r['kind'] == 'user' for r in dialogue):
            order = ['user', 'answer'] * len(answers)
            if importing and cut and dialogue[0]['kind'] == 'answer':
                order.pop(0)
            require([r['kind'] for r in dialogue] == order, 'marker')
        self.visible = rows
        return True

    def verify_timeline(self):
        items, seen = self.items(), len(self.visible)
        require(items[:seen] == self.visible and all(of_the_tool(r) for r in items[seen:]), 'delivery')
        self.visible = items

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
        version = until(lambda: self.box.opened_version(self.task), timeout=7, why='version')
        require(version == self.version, 'version')
        self.verify()
        self.visible = []

    def close(self):
        require(self.check_task(self.call('close', stopRunning=False))['state'] == 'closed', 'running')
        until(lambda: not self.box.scopes(self.task))

    def send(self, action, text, images=None, watch=None, wake=None):
        if wake is None:
            chat = until(self.snapshot)
            self.verify()
        else:
            chat = self.snapshot(allow_off=True)
            require(chat and chat['process'] == 'off', 'running')
            self.verify(resting=True)
        self.verify_timeline()
        if watch:
            require(action == 'delegate' and action in self.sent and not self.expected, 'duplicate')
        else:
            self.reserve(action)
        submitted, opened = time.monotonic(), None
        response = self.call('submit', generation=chat['generation'], requestId=uuid.uuid4().hex,
                             how=dict(type='send'), content=dict(type='text', text=text, images=images or []))
        require(response['state'] in ('queued', 'sending', 'accepted') and response.get('id'), 'delivery')
        self.changing = False
        self.expected += 1
        interrupted, active = False, None

        def done():
            nonlocal interrupted, active, opened
            if watch:
                watch()
            now = self.snapshot(False, allow_off=wake is not None and opened is None)
            if wake is not None and now:
                if now['process'] == 'off':
                    now = None
                elif opened is None:
                    opened = time.monotonic()
                    wake['openMs'] = round((opened - submitted) * 1000)
            items = self.items()
            require(items[:len(self.visible)] == self.visible, 'delivery')
            if not now:
                return False
            if turn := now['turn']:
                require(turn['by'] == 'user' and active in (None, turn['id']), 'delivery')
                active = turn['id']
                if action == 'stop' and interrupted is False:
                    try:
                        self.call('interrupt', generation=now['generation'], what=dict(type='turn', turn=active))
                        interrupted = True
                    except Stop as error:
                        if str(error) != 'turn_over':
                            raise
                        interrupted = None
            if turn or now['sending'] is not None or now['queue']['items']:
                return False
            if wake is not None:
                wake['answerMs'] = round((time.monotonic() - opened) * 1000)
            self.verify()
            rows = items[len(self.visible):]
            answers = turn_replies(rows, response['id'], active, action == 'delegate')
            require(not now['pending'], 'delivery')
            if action == 'delegate':
                self.calls = [body(r) for r in rows if r['kind'] == 'tool']
            self.visible = items
            self.answers.extend(answers)
            if action == 'stop':
                self.stop_text, self.stop_answers = text, answers
                stopped = interrupted and any(r.get('code') == 'turnStopped' for r in rows)
                count = '\n'.join(map(str, range(1, 21)))
                require(count.startswith(''.join(answers)) if stopped else answers == [count], 'delivery')
                return 'ok' if stopped else 'ended'
            require(answers and answers[0], 'delivery')
            return answers[-1]
        return until(done, .03 if watch else .15)

    def first(self, *model):
        require(not any(self.work.iterdir()), 'folder')
        cap = self.box.rpc('capabilities', profile=self.tool, fresh=True)
        require(cap['state'] != 'signIn', 'login')
        require(cap['state'] == 'ready', 'tool')
        version = cap['version'] or ''
        require(re.fullmatch(r'\d{1,5}\.\d{1,5}\.\d{1,5}', version), 'version')
        self.version = version
        require(any(p['value'] == self.settings['permission'] for p in cap['permissions']), 'permission')
        # Another model the tool offers, where the login of its usual one has run out.
        if model := ' '.join(model):
            require(any(m['value'] == model for m in cap['models'] or []), 'settings')
            self.settings['model'] = model
        self.open()
        answer = self.send('first', f'아무 작업도 하지 말고 표식 {self.marker}만 기억하고 한 줄로 그대로 답하세요.')
        require(answer.strip() == self.marker, 'marker')

    def picture(self, model=None, effort=None):
        if model == 'skip':
            return 'skipped'
        chat = until(self.snapshot)
        self.verify()
        if model:
            offered = next((m for m in chat['models'] or [] if m['value'] == model), None)
            require(offered and model != chat['reported'].get('model') and
                    (not effort or effort in offered['efforts']), 'settings')
            self.changing = self.tool == 'codex'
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
        question = '그림의 색 이름과 첫 표식만 공백 하나로 구분해' if images else '첫 표식만'
        answer = self.send('picture', f'아무 작업도 하지 말고 {question} 한 줄로 답하세요.', images).strip()
        if not images:
            require(answer == self.marker, 'marker')
            return 'image'
        require(answer in {f'{red} {self.marker}' for red in ('빨강', '빨간색', '적색', 'red', 'Red')}, 'image')

    def resume(self, terminal=False):
        if terminal is not True:
            require(terminal in (False, 'skip'), 'settings')
            until(self.snapshot)
            self.verify()
            self.verify_timeline()
            self.close()
            if terminal:
                return 'skipped'
        self.open(True)
        marker = self.second if terminal else self.marker
        if not self.check_history():
            which = '터미널에서 마지막으로 준' if terminal else '첫'
            answer = self.send('back' if terminal else 'resume', f'아무 작업도 하지 말고 {which} 표식만 답하세요.')
            require(answer.strip() == marker, 'marker')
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
        self.check_history()
        info, generation = self.call('delegation'), until(self.snapshot)['generation']
        require(info['enabled'] and info['limit'] == 3 and not info['used'], 'child-count')
        switched, task, single = False, None, False

        def poll(final=False):
            nonlocal switched, task, single
            result = self.call('children')
            checkpoint()
            bound = [i for i in result['children'] if i['task']]
            self.started = len(bound)
            require(result['used'] <= 1 and len(result['children']) <= 1, 'child-count')
            item = bound[0] if bound else None
            sent = 0
            if item:
                require(task in (None, item['task']) and item['profile'] == child, 'session')
                task = item['task']
                _, sent, rows = self.box.stored(task)
                require(sent <= 1 and rows <= 1, 'child-count')
            if not switched and ((sent and self.box.dispatched(task)) or (final and not result['used'])):
                off = self.call('set_delegation', generation=generation, version=info['version'], enabled=False, pairs=[])
                checkpoint()
                require(off['enabled'] is False and off.get('used', 0) <= 1, 'child-count')
                switched = True
                result = self.call('children')
                self.started = sum(bool(i['task']) for i in result['children'])
            if switched:
                require(result['enabled'] is False and len(result['children']) == self.started == result['used'] == 1,
                        'child-count')
                require(item and result['children'][0]['task'] == task, 'session')
            self.box.check_calls(self.task)
            if item:
                require(item.get('request') is None, 'question')
                history = self.items(task)
                if item['state'] not in ('preparing', 'running'):
                    require(switched and item['state'] == 'finished' and sent == rows == 1, 'delivery')
                    single = True
                    require(says_five((turn_replies(history, many=True) or [''])[-1]) and says_five(item['answer']), 'marker')
                    checkpoint(renew=True)
                    return item
            # Do not extend the deadline between marking the send and confirming off.
            checkpoint(renew=not sent or switched)

        try:
            with poll_deadline() as checkpoint:
                answer = self.send('delegate', '등록한 대상 한 곳에 ‘둘 더하기 셋의 답만 말하고 아무 작업도 하지 마세요’를 한 번 맡겨 답만 알려 주세요.', watch=poll)
                require(says_five(answer), 'marker')
                item = until(lambda: poll(final=True), .03)
        finally:
            if single:  # One start, one send, switched off: the other two cannot happen any more.
                self.counts[child] -= 2
                self.sync()
        require(item['folder'] == pair['place']['path'], 'folder')
        require(self.box.rpc('get', id=task)['delegatedBy'] == self.task, 'session')
        require(self.box.rpc('close', id=task, stopRunning=False)['state'] == 'closed', 'running')

    def terminal(self):
        if self.tool in CONSENT:
            if 'delegate' in self.sent:
                until(self.snapshot)
                self.verify()
                self.verify_timeline()
                self.close()
            return 'consent'
        if 'delegate' not in self.sent:
            self.open(True)
            self.check_history()
        until(self.snapshot)
        self.verify()
        self.verify_timeline()
        plan = self.call('terminal_plan')
        perm = self.settings['permission']
        require(plan['used'] and not plan.get('needsConfirmation')
                and plan.get('folderSettings') in ('allow', 'exclude'), 'trust')
        require(plan['rightsKnown'] and not plan['rights'] and plan.get('chosenPermission') == perm
                and plan.get('currentPermission') == perm and plan.get('carriedPermission') == perm
                and 'uncarriedPermission' not in plan,
                'permission')
        result = self.call('to_terminal', generation=plan['generation'], plan=plan['plan'], stopRunning=False)
        task = self.check_task(result['task'], 'cli')
        session = self.cid
        require(task['sessionId'] == session and not result['withdrawn'], 'session')
        require(result.get('carriedPermission') == perm and 'uncarriedPermission' not in result, 'permission')
        require(input('같은 대화·권한·빈 입력칸 확인 후 ready > ') == 'ready', 'question')
        task = self.check_task(self.call('get'), 'cli')
        require(task['sessionId'] == session and not task['toolExited'] and task['state'] in ('idle', 'running'), 'running')
        require(self.box.scopes(self.task), 'running')
        before = len(task['followUps'])
        self.second = secrets.token_hex(6)
        self.reserve('terminal')
        prompt = f'아무 작업도 하지 말고 표식 {self.second}만 기억하고 한 줄로 그대로 답하세요.'
        sent = self.check_task(self.call('send', text=prompt), 'cli')
        require(sent['sessionId'] == session and len(sent['followUps']) == before + 1
                and sent['followUps'][-1]['text'] == prompt and sent['followUps'][-1]['delivery'] == 'delivered',
                'delivery')
        require(input('답 확인과 도구 정상 종료 후 closed > ') == 'closed', 'question')
        task = self.check_task(self.call('get'), 'cli')
        require(task['toolExited'] and task['sessionId'] == session, 'running')
        require(task['followUps'] == sent['followUps'], 'delivery')
        ended = self.call('close', stopRunning=False)
        require(ended['state'] == 'closed' and ended['sessionId'] == session, 'running')
        self.answers.append(self.second)
        self.resume(True)
        return self.stop()

    def stop(self):
        if self.counts[self.tool] >= LIMIT[self.tool]:
            self.close()
            return 'budget'
        reason = self.send('stop', '아무 작업도 하지 말고 1부터 20까지 한 줄씩 세세요.')
        self.close()
        return reason

    def halt(self):
        # The conversation of the import stays as it is: this one is new.
        self.cid = None
        self.open()
        return self.stop()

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
            require(not alone or units(original.name) == [original.scope], 'running')
            self.check_import(self.box.rpc('import_session', **params, projectId=None,
                                           requestId=uuid.uuid4().hex, conversation=self.cid, alone=alone))
            if self.tool != 'claude':
                self.check_history(importing=True)
            require(self.box.rpc('history_delete', ids=[self.task])['deleted'] == [self.task], 'session')
            listed()
            require(original.rpc('past', id=previous)['carryOn']['state'] == 'ready', 'session')
        finally:
            other, self.box = self.box, original
            other.finish()

def new_box():
    return Box(Path('/var/tmp') / ('test-' + secrets.token_hex(6)))

def run(binary, output, watch, path):
    box = new_box()
    with ledger(path) as (counts, sync), open(output, 'x', encoding='utf-8') as log:
        journeys = {name: Journey(box, name, counts, sync) for name in LIMIT}
        def record(row):
            print(json.dumps(row), file=log, flush=True)
            print(row['tool'], row['step'], row['verdict'], row['reason'], flush=True)
        try:
            box.prepare()
            box.start(binary, watch)
            print('OpenCode 키 만료와 Pi 모델 사용 불가 이력이 있습니다. 질문이 나오면 중단하세요.')
            print('터미널 이동은 별도 동의가 필요해 NOT_RUN:', ', '.join(CONSENT))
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
                    configure_rest(box)
                    box.start(binary, watch)
                    continue
                require(len(words) >= 2 and words[0] in LIMIT and words[1] in [*'1234567', 'rest'], 'duplicate')
                journey, number = journeys[words[0]], 'rest' if words[1] == 'rest' else int(words[1])
                require(later == (number == 'rest' or number > 3) and len(words) <= {1: 4, 2: 4, 3: 3, 4: 3}.get(number, 2), 'settings')
                record(journey.step(number, *words[2:], after_next=later))
                if journey.failed:
                    break
        finally:
            box.finish()
            for j in journeys.values():
                for n in range(j.number, 7):
                    record(dict(tool=j.tool, version=j.version, source=box.sha, sourceVerified=False, step=n, counts={}, modelCalls=None,
                                connection=METHOD[j.tool], verdict='NOT_RUN', reason='aborted', ms=0))

def main(args):
    parser = argparse.ArgumentParser()
    parser.add_argument('command', choices=['prepare'])
    parser.add_argument('binary', type=Path)
    parser.add_argument('output')
    parser.add_argument('--ledger', required=True)
    parser.add_argument('--watch', action='store_true')
    opts = parser.parse_args(args)
    run(opts.binary.resolve(strict=True), opts.output, opts.watch, opts.ledger)


if __name__ == '__main__':
    os.umask(0o077)
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(1))
    try:
        main(sys.argv[1:])
    except (Exception, KeyboardInterrupt):
        sys.exit('중단됨. 실행 기록과 정리 여부를 확인하세요.')
