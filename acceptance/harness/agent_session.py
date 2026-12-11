"""RPC, tmux and MCP interactions for one group of owned agent tasks."""
import json
import os
import stat
import time
from agent_inputs import (
    ACCEPT_AGENTS, AGENT_ID, COMMAND_ECHO, COMMAND_SETTLE, INPUT_MARKERS, KEY_TEXTS, POLL, Refused,
    START_SCRIPT_LIMIT, TIMEOUTS, TOOLS, TYPED_PROMPTS, TurnBudget, bounded, input_echo, input_row,
    redact, text_for,
)
from agent_pane import digest_lines, start_script_binary, trust_probe
from common import dump, ensure_trust, redact_text, trust_context
from pathlib import Path


class Live:
    """One run's live context: owned RPC, manifest, pane, MCP and the per-case evidence."""

    def __init__(self, rpc, load, record, evidence, answers, nonce, pane, mcp, budget=None, clock=time, home=None, counter=None,
                 surface='wsl-artifact', windows_half=None):
        self.rpc, self.load, self.record_case, self.answers, self.nonce = rpc, load, record, answers, nonce
        self.pane, self.mcp, self.clock = pane, mcp, clock
        self.budget = budget or TurnBudget()
        self.home = Path(home) if home else Path.home()
        self.cases = Path(evidence) / 'cases'
        self.cases.mkdir(mode=0o700, exist_ok=True)
        self.data = {}
        # One index source per run for titles and branches (shared with daemon_rows).
        self.next_index = counter or iter(range(1, 500)).__next__
        self.sn2 = {}
        # 'wsl-artifact' in the WSL-only flows, 'installed-native' in the Windows flows; windows_half is
        # the R-IOP½ sentence a WSL-only run adds to the half-rows (U1, U1 추가).
        self.surface, self.windows_half = surface, windows_half
        self.claude_trusted, self.codex_config_sha256 = trust_probe(self.home)
        self.task_projects = {}  # agent id -> project id, for the discard preview at the end
        self.task_tools = {}  # agent id -> tool, for typed prompts (M8)
        self.task_cases = {}  # agent id -> the case that created it, which keeps its `toolBinary` (round 2 item 5)
        self.binaries = set()  # agent ids whose start script was read (once each)

    # evidence
    def note(self, case, key, value):
        self.data.setdefault(case, {}).setdefault(key, []).append(value)

    def put(self, case, key, value):
        self.data.setdefault(case, {})[key] = value

    def finish(self, case, status, reason=None, partial=None, failure=None, **details):
        row = self.data.get(case, {})
        # Item 6: the failed tmux commands of this case (the unchecked queries too), with exit code and redacted stderr.
        failed = [entry for entry in self.pane.log if entry.get('case') == case and entry['exit']][-20:]
        # Round 2 item 2: pi's passive update banners this case's captures showed, and how many captures showed each;
        # round 4 item 1: `cut` on a banner cut at the capture's top edge.
        notices = [{key: n[key] for key in ('lines', 'seen', 'cut') if key in n} for n in getattr(self.pane, 'notices', []) if n['case'] == case]
        dropped = getattr(self.pane, 'notices_dropped', {}).get(case)
        # D2: how often this case waited for the pane after a key, the longest wait, and the waits that ended without two equal captures.
        settled = [entry for entry in getattr(self.pane, 'settles', []) if entry.get('case') == case]
        if settled:
            row = {**row, 'keySettles': {'count': len(settled), 'maxWaitSeconds': max(entry['waited'] for entry in settled),
                                         'unstable': [entry for entry in settled if not entry['stable']][-20:]}}
        dump(self.cases / (case + '.json'), {'case': case, 'status': status, 'reason': reason, 'partial': partial, 'surface': self.surface, **row,
                                             **({'tmuxFailures': failed} if failed else {}), **({'passiveNotices': notices} if notices else {}),
                                             **({'passiveNoticesDropped': dropped} if dropped else {}), 'budget': self.budget.snapshot()})
        files = ['cases/' + case + '.json'] + (['cases/' + case + '-mcp.json'] if (self.cases / (case + '-mcp.json')).exists() else [])
        details.setdefault('surface', self.surface)
        self.record_case(case, status, files, reason, partial=partial, failure=failure, **details)

    # product calls
    def create(self, case, tool, project, prompt):
        m = self.load()
        project_id = (m.get('projectIdByName') or {}).get(project)
        if not project_id:
            project_id = self.rpc('projects.add', {'path': m['projectPaths'][project]})['id']
        self.budget.check(tool)
        index = self.next_index()
        worktree = True
        # Fix round 1 item 5: the app's create preview (NewTaskDialog.tsx:85-91), with the same worktree value, right before.
        self.note(case, 'trust', ensure_trust(self.rpc, trust_context(project_id, 'create', worktree=worktree)))
        params = {'projectId': project_id, 'title': 's7-%s-%d' % (tool.replace('s7-shell', 'shell'), index), 'profile': tool,
                  'worktree': worktree, 'prompt': text_for(self.nonce, prompt), 'branch': 's7-%s-%d' % (self.nonce, index)}
        task = self.rpc('agents.create', params)
        if tool in self.budget.limits:
            self.budget.took(tool)
        self.task_projects[task['id']] = project_id
        self.task_tools[task['id']] = tool
        self.task_cases[task['id']] = case
        self.note(case, 'creates', {'tool': tool, 'prompt': prompt, 'id': task['id'], 't': round(self.clock.monotonic(), 3)})
        return task

    def send(self, case, tool, agent_id, key):
        text = text_for(self.nonce, key)  # a non-fixed key is a harness error, never a recorded product refusal
        if tool in self.budget.limits:
            self.budget.check(tool)
        started = self.clock.monotonic()
        try:
            task = self.rpc('agents.send', {'id': agent_id, 'text': text})
            row = {'path': 'agents.send', 'text': key, 'result': 'accepted', 'state': task.get('state')}
            if tool in self.budget.limits:
                self.budget.took(tool)
        except Exception as error:
            row = {'path': 'agents.send', 'text': key, 'result': 'refused', 'code': getattr(error, 'code', None), 'message': str(error)[:300]}
        row['ms'] = round((self.clock.monotonic() - started) * 1000)
        self.note(case, 'sends', row)
        return row

    def mcp_send(self, case, tool, client, agent_id, key):
        if tool in self.budget.limits:
            self.budget.check(tool, 'mcp')
        result, text = client.send(agent_id, text_for(self.nonce, key))
        if result == 'accepted' and tool in self.budget.limits:
            self.budget.took(tool, 'mcp')
        row = {'path': 'mcp', 'text': key, 'result': result, 'reply': redact_text(text[:300], 300)}  # the first 300 characters, as before
        self.note(case, 'sends', row)
        self.mcp_evidence(case, client.pairs[-1:])
        return row

    def mcp_evidence(self, case, pairs):
        """cases/<ID>-mcp.json: this case's request/response pairs, at most 20 kB (changes §8.1.3)."""
        path = self.cases / (case + '-mcp.json')
        rows = json.loads(path.read_text()) if path.exists() else []
        rows += list(pairs)
        if len(json.dumps(rows, ensure_ascii=False)) <= 20000:
            dump(path, rows)

    def get(self, agent_id):
        task = self.rpc('agents.get', {'id': agent_id})
        if isinstance(task, dict) and task.get('terminalId') and agent_id not in self.binaries:
            self.read_tool_binary(agent_id)  # the first reply that names the terminal: the start script exists, the task runs
        return task

    def read_tool_binary(self, agent_id):
        """Round 2 item 5 (P-DEF-1 evidence): which binary a real-tool task ran, from its owned start script, read once
        and never executed. Only the `export PATH=` lines (redacted), the program the tool line runs and, for a bare
        name, the realpath of <PATH-front folder>/<program> go to the creating case as `toolBinary`. A read that fails
        is recorded as `error`; it never raises."""
        tool, case = self.task_tools.get(agent_id), self.task_cases.get(agent_id)
        if tool not in TOOLS or case is None or agent_id in self.binaries or not isinstance(agent_id, str) or not AGENT_ID.fullmatch(agent_id):
            return
        self.binaries.add(agent_id)
        entry = {'agentId': agent_id, 'tool': tool}
        try:
            path = self.home / ACCEPT_AGENTS / agent_id / 'start.sh'
            info = os.lstat(path)
            if not stat.S_ISREG(info.st_mode) or info.st_size > START_SCRIPT_LIMIT:
                raise ValueError('start.sh is not a regular file of at most %d bytes' % START_SCRIPT_LIMIT)
            descriptor = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC)
            with os.fdopen(descriptor, 'rb') as stream:
                data = stream.read(START_SCRIPT_LIMIT + 1)
            if len(data) > START_SCRIPT_LIMIT:
                raise ValueError('start.sh grew past %d bytes' % START_SCRIPT_LIMIT)
            parsed = start_script_binary(data.decode('utf-8', 'replace'))
            entry.update(program=bounded([parsed['program']])[0] if parsed['program'] else None, pathLines=bounded(parsed['pathLines'][-10:]),
                         resolved=bounded([parsed['resolved']])[0] if parsed['resolved'] else None)
        except Exception as error:
            entry['error'] = '%s: %s' % (type(error).__name__, redact_text(str(error), 300))
        self.note(case, 'toolBinary', entry)

    def listed(self, agent_id):
        for item in self.rpc('agents.list', {}).get('items') or []:
            if item.get('id') == agent_id:
                return item
        return None

    def terminal(self, agent_id, timeout=None):
        """The task's tmux terminal. agents.create replies `preparing` (crates/agents/src/create.rs:177) before the product
        names one, so a task still preparing is polled, bounded by TIMEOUTS['start']."""
        deadline = self.clock.monotonic() + (TIMEOUTS['start'] if timeout is None else timeout)
        while True:
            task = self.get(agent_id)
            if task.get('terminalId') or task.get('state') not in ('preparing', None) or self.clock.monotonic() >= deadline:
                return task.get('terminalId')
            self.clock.sleep(POLL * 5)

    def capture(self, case, tid, tool=None, keep=True):
        lines = self.pane.capture(tid, tool)
        if keep:
            self.note(case, 'captures', {'t': round(self.clock.monotonic(), 3), 'lines': redact(lines)})
        return lines

    def press(self, case, tid, key, rule=None, project=None):
        self.pane.key(tid, key, rule, project)
        self.note(case, 'keys', {'t': round(self.clock.monotonic(), 3), 'key': key, 'rule': rule})
        if key != 'Enter':
            # D2: nothing follows a key before the pane has settled, a product send (agents.send, MCP) included.
            self.settle(tid)

    def settle(self, tid, tool=None):
        """D2: Pane.settle for a key or paste this pane has not settled after; None when there is none."""
        settle = getattr(self.pane, 'settle', None)
        return settle(tid, tool) if settle else None

    def command(self, case, tid, text, tool):
        """Type a command and submit it once the tool's input row is exactly the text (D8, Ruling 153; D2, 1.0.1).

        The pane is settled after any earlier key and captured before the text is typed. Enter is pressed only after a
        capture, and COMMAND_SETTLE later a second one, show the text as exactly the input row (input_echo); the pane's own
        Enter rule (i) checks the same on that last capture. Returns False when the row never was the text (no Enter) or
        codex kept the text in its composer after Enter."""
        self.settle(tid, tool)
        before = self.capture(case, tid, tool)
        self.type(case, tid, text)
        deadline = self.clock.monotonic() + COMMAND_ECHO
        while True:
            lines = self.capture(case, tid, tool)
            shown, row = input_echo(lines, tool, text, before)
            if shown:
                break
            if self.clock.monotonic() >= deadline:
                return self.no_echo(case, tid, tool, text, before, row)
            self.clock.sleep(POLL)
        self.clock.sleep(COMMAND_SETTLE)
        shown, row = input_echo(self.capture(case, tid, tool), tool, text, before)
        if not shown:
            return self.no_echo(case, tid, tool, text, before, row)
        self.press(case, tid, 'Enter', 'command')
        if tool != 'codex':
            return True
        deadline = self.clock.monotonic() + COMMAND_ECHO
        while True:
            lines = self.capture(case, tid, tool)
            if input_row(lines, tool) != text:  # the composer is the last `›` row; a transcript row above it does not count
                return True
            if self.clock.monotonic() >= deadline:
                break
            self.clock.sleep(POLL)
        self.press(case, tid, 'C-u')
        self.note(case, 'leftover', text)
        return False

    def no_echo(self, case, tid, tool, text, before, row):
        """The input row is not exactly the command: no Enter is sent. What the typing left on a known input row is cleared
        with C-u, so the next command does not land on it; a screen without a known input row gets no key at all."""
        was = input_row(before, tool)
        self.note(case, 'noEcho', text)
        self.note(case, 'inputRows', {'text': text, 'before': None if was is None else bounded([was])[0],
                                      'after': None if row is None else bounded([row])[0]})
        if INPUT_MARKERS.get(tool) and row is not None and row != was:
            self.press(case, tid, 'C-u')
            self.note(case, 'cleared', text)
        return False

    def tool_of(self, tid):
        """The profile of the recorded owned task whose terminal this is, or None."""
        for agent_id, row in (self.load().get('agents') or {}).items():
            if tid in (row.get('terminalIds') or []):
                return self.task_tools.get(agent_id) or row.get('profile')
        return None

    def type(self, case, tid, text, cl3_folder=None):
        tool = None
        if text in TYPED_PROMPTS:
            tool = self.tool_of(tid)
            if tool not in self.budget.limits:
                raise Refused('A typed prompt needs the turn budget of a known tool; this terminal has none')
            self.budget.check(tool, 'tmux')
        self.pane.type_text(tid, text, cl3_folder)
        if tool:
            self.budget.took(tool, 'tmux')
        self.note(case, 'keys', {'t': round(self.clock.monotonic(), 3), 'text': text if text in KEY_TEXTS else 'CL3-command'})

    def watch(self, case, agent_id, until, timeout, tool=None, settle=1.5):
        """Poll agents.get, agents.list and the pane every 100 ms until a state in `until`, then settle."""
        rows, start, done_at = [], self.clock.monotonic(), None
        deadline = start + timeout
        task = None
        while True:
            tick = self.clock.monotonic()
            task = self.get(agent_id)
            item = self.listed(agent_id)
            tid = task.get('terminalId')
            lines = self.pane.capture(tid, tool) if tid else []
            rows.append({'t': round(tick - start, 3), 'get': task.get('state'), 'list': (item or {}).get('state'),
                         'attention': bool(task.get('attention')), 'pane': digest_lines(lines), 'ok': any('OK' in line for line in lines)})
            if done_at is None and (item or {}).get('state') in until:
                done_at = tick
            if done_at is not None and tick - done_at >= settle:
                break
            if tick >= deadline:
                break
            self.clock.sleep(max(0.0, POLL - (self.clock.monotonic() - tick)))
        self.note(case, 'transitions', rows[-400:])
        if rows:
            self.note(case, 'captures', {'t': round(self.clock.monotonic(), 3), 'lines': redact(lines)})
        return rows, task

    def wait_pane(self, case, tid, predicate, timeout, tool=None):
        start = self.clock.monotonic()
        while True:
            lines = self.pane.capture(tid, tool)
            if predicate(lines):
                self.note(case, 'captures', {'t': round(self.clock.monotonic(), 3), 'lines': redact(lines)})
                return lines, round(self.clock.monotonic() - start, 3)
            if self.clock.monotonic() - start >= timeout:
                self.note(case, 'captures', {'t': round(self.clock.monotonic(), 3), 'lines': redact(lines)})
                return None, None
            self.clock.sleep(POLL)

    def end(self, case, agent_id):
        """End an owned task through the product as the app's discard (useReviewAction.ts:65-75): the preview with the
        task id, agents.discard_check, then agents.discard."""
        try:
            project_id = (self.task_projects.get(agent_id) or ((self.load().get('agents') or {}).get(agent_id) or {}).get('projectId')
                          or self.get(agent_id).get('projectId'))
            self.note(case, 'trust', ensure_trust(self.rpc, trust_context(project_id, 'discard', agent_id=agent_id)))
            check = self.rpc('agents.discard_check', {'id': agent_id})
            expect = {'headOid': check['headOid'], 'unmergedCommits': check['unmergedCommits']}
            if check.get('fingerprint') is not None:
                expect['discardFingerprint'] = check['fingerprint']
            self.rpc('agents.discard', {'id': agent_id, 'expect': expect})
            self.note(case, 'ended', {'id': agent_id, 'how': 'discard'})
        except Exception as error:
            self.note(case, 'ended', {'id': agent_id, 'error': str(error)[:300]})

    def doctor_rows(self):
        checks = self.rpc('system.doctor', {}).get('checks') or []
        return {c['id']: {'status': c.get('status'), 'message': str(c.get('message', ''))[:200]} for c in checks if str(c.get('id', '')).startswith('tool.')}
