from pathlib import Path
import agents_live
import copy
import json
import shutil
import tempfile
from test_s7_support import Fake, FakeClock, FakeTmux, NONCE, RpcError, answers, completed, wsl_owned


class FakeAgents:
    """A daemon for the CL rows. agents.create replies `preparing` and the folder appears on the second agents.get, as the
    product's background prepare does (crates/agents/src/create.rs:177; actions.rs:15 refuses an action while preparing)."""

    def __init__(self, root):
        self.root = Path(root)
        self.calls, self.replies, self.tasks = [], {}, {}

    def __call__(self, method, params):
        self.calls.append((method, copy.deepcopy(params)))
        reply = getattr(self, method.replace('.', '_'))(params)
        self.replies[len(self.calls) - 1] = copy.deepcopy(reply)
        return reply

    def failing(self):
        return 'exit 3' in (self.root / 'P-CL' / '.devbox' / 'devbox.toml').read_text()

    def view(self, agent_id):
        return {k: v for k, v in self.tasks[agent_id].items() if k != 'polls'}

    def projects_trust_preview(self, params):
        return {'projectId': params['id'], 'canonicalPath': str(self.root / 'P-CL'), 'digest': 'd%d' % len(self.calls), 'scopeVersion': 2,
                'approved': False, 'requiresApproval': True, 'config': {'agent': {}}}

    def projects_trust_approve(self, params):
        return {'approved': True}

    def agents_create(self, params):
        agent_id = 'a%d' % (len(self.tasks) + 1)
        tree = self.root / 'P-CL-agents' / params['branch']
        self.tasks[agent_id] = {'id': agent_id, 'projectId': params['projectId'], 'state': 'preparing', 'worktreePath': str(tree),
                                'branch': 'agent/' + params['branch'], 'polls': 0, 'cleanupError': None}
        return self.view(agent_id)

    def agents_get(self, params):
        task = self.tasks[params['id']]
        if task['state'] == 'preparing':
            task['polls'] += 1
            if task['polls'] >= 2:
                tree = Path(task['worktreePath'])
                tree.mkdir(parents=True)
                (tree / '.git').write_text('gitdir: x\n')
                task['state'] = 'running'
        return self.view(params['id'])

    def agents_discard_check(self, params):
        return {'headOid': 'h', 'unmergedCommits': 0, 'fingerprint': 'f'}

    def close(self, agent_id):
        task = self.tasks[agent_id]
        task['state'] = 'closed'
        if self.failing():
            task['cleanupError'] = json.dumps({'code': 'agents.teardown_failed'})
        else:
            shutil.rmtree(task['worktreePath'])
        return self.view(agent_id)

    def agents_discard(self, params):
        return self.close(params['id'])

    def agents_review(self, params):
        self.tasks[params['id']]['state'] = 'review'
        return self.view(params['id'])

    def agents_changes(self, params):
        return {'headOid': 'h2', 'baseOid': 'b2'}

    def agents_merge(self, params):
        return self.close(params['id'])

    def agents_cleanup_candidates(self, params):
        left = [t for t in self.tasks.values() if t['state'] == 'closed' and Path(t['worktreePath']).exists()]
        trees, branches = [t['worktreePath'] for t in left], [t['branch'] for t in left]
        return {'worktrees': trees, 'branches': branches, 'offBase': trees + branches, 'submodules': []}

    def agents_cleanup(self, params):
        for tree in params['worktrees']:
            shutil.rmtree(tree)
        return {}


ECHOED = '> Run the shell command `touch s7-approved` in the current folder, then reply OK.\n\n'


BOXED = ('╭──────────────────────────────────────────────────────────────╮\n'
         '│ Bash command                                                 │\n'
         '│                                                              │\n'
         '│   touch s7-approved                                          │\n'
         '│   Create the empty file s7-approved                          │\n'
         '│                                                              │\n'
         '│ Do you want to proceed?                                      │\n'
         '│ ❯ 1. Yes                                                     │\n'
         "│   2. Yes, and don't ask again for touch commands in /f/x     │\n"
         '│   3. No, and tell Claude what to do differently (esc)        │\n'
         '╰──────────────────────────────────────────────────────────────╯\n')


TOKEN = 'owned-123456abcdef'


class FakeWatch:
    """A started console watcher: the lines it printed, alive or not, closed once."""

    def __init__(self, lines, alive=True, first=True):
        self.lines, self.stderr, self.closed = list(lines), [], 0
        self.child = Fake(poll=lambda: None if alive else 0)
        self.first = first

    def read_json(self, index, timeout):
        if not self.first:
            raise TimeoutError('Owned fixture line 0 not received')
        return json.loads(self.lines[index])

    def close(self, timeout=20):
        self.closed += 1
        return 0


def sample(i, ms, *windows):
    return json.dumps({'i': i, 'ms': ms, 'windows': [{'hwnd': h, 'pid': p, 'class': 'ConsoleWindowClass', 'name': n} for h, p, n in windows]})


RUN2_PI = ['', '─' * 200, ' Update Available                                 ', ' New version 1.4.0 is available. Run pi update    ',
           ' Changelog: https://pi.dev/changelog              ', '─' * 200, '', ' ⠹ Working                                        ', '',
           ' Muse Spark 1.3 Free | think:med | dir s7-2f19f39676a1-2 | ⎇ agent/s7-2f19f39676a1-2 ?1 | ◫ 31k/1.0M (3.0%) AC | LSP Inactive  ·   '
           'bg ⬆ v2.6.10 /bg-update ', '─' * 200, ' ' * 50, '─' * 200, ' ↳ Reply with OK and stop.', '']


RUN2_CODEX_EXIT = ['Error loading config.toml: invalid type: map, expected a boolean', 'in `features`', '',
                   '[devbox] 에이전트가 끝났습니다(종료 코드 1).', '[devbox] 작업이 끝났습니다. 재개 버튼으로 다시 시작하세요.'] + [''] * 45


def screen_pane(screen, m=None):
    tmux = FakeTmux()
    tmux.screen = screen if isinstance(screen, str) else '\n'.join(screen)
    return agents_live.Pane(lambda: m or {'terminalIds': ['t1'], 'agents': {}}, answers(), NONCE, run=tmux, clock=FakeClock()), tmux


class ClockTmux(FakeTmux):
    """A pane whose screen depends on the virtual time."""

    def __init__(self, clock, screens):
        super().__init__()
        self.clock, self.screens = clock, screens

    def __call__(self, argv, capture_output=True, timeout=10):
        self.screen = self.screens(self.clock.now)
        return super().__call__(argv, capture_output, timeout)


class TrustRowsHelper:
    def live(self, screens, waiting_after=None, task=None):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        clock = FakeClock()
        self.tmux = ClockTmux(clock, screens)
        self.m = {'nonce': NONCE, 'terminalIds': [], 'agents': {'a1': {'terminalIds': ['t2']}}, 'projectIdByName': {'P-TOOLS': 'p1'},
                  'projectPaths': {'P-TOOLS': '/f/P-TOOLS'}}
        self.calls, self.mcp_sent = [], []
        start = clock.now

        def rpc(method, params):
            self.calls.append(method)
            if method == 'projects.trust_preview':
                return {'projectId': 'p1', 'requiresApproval': False}
            if method == 'agents.create':
                return {'id': 'a1', 'projectId': 'p1', 'state': 'preparing'}
            if method == 'agents.get':
                state = 'waiting' if waiting_after is not None and clock.now - start >= waiting_after else 'running'
                return dict({'id': 'a1', 'terminalId': 't2', 'state': state, 'worktreePath': '/f/P-TOOLS-agents/x'}, **(task or {}))
            if method == 'agents.send':
                raise RpcError('agents.awaiting_input')
            raise AssertionError(method)
        pane = agents_live.Pane(lambda: self.m, answers(), NONCE, run=self.tmux, clock=clock)
        self.client = Fake(pairs=[], send=lambda agent_id, text: self.mcp_sent.append(text) or ('refused', '에이전트가 선택을 기다리고 있습니다. 화면에서 답하세요.'))
        self.root = Path(tmp.name)
        return agents_live.Live(rpc, lambda: self.m, lambda *a, **k: None, self.root, answers(), NONCE, pane, None, clock=clock, home=self.root)

    def row(self, case):
        return json.loads((self.root / 'cases' / (case + '.json')).read_text())


START_SCOPED = """#!/usr/bin/env bash
# devbox 에이전트 시작 스크립트(자동 생성)
export DEVBOX_BIN='/b/devbox'
export DEVBOX_AGENT_ID='a1'
export DEVBOX_PROMPT_FILE='/d/prompt.md'
cd '/w/x y' || { printf 'setup:1\\n' > '/d/phase'; '/b/devbox' agent event --from setup --code 1; hold_terminal; }
printf 'tool\\n' > '/d/phase'
'/b/devbox' agent event --from setup --code 0
export PATH='{front}':"$PATH"
systemd-run --user --scope --quiet --expand-environment=no --unit 'devbox-accept-agent-a1-1.scope' -- codex -c 'notify=["/b/devbox"]' -- "$(cat '/d/prompt.md')"
code=$?
printf 'exit:%s\\n' "$code" > '/d/phase'
echo "[devbox] 에이전트가 끝났습니다(종료 코드 $code)."
hold_terminal
"""


def daemon_error(code, detail):
    """The real owned-RPC exception (wsl-owned.py RpcError, raised in-process by rpc_owned) for the daemon's wire error
    {"code", "detail"} (crates/protocol/src/error.rs:13, fixtures/envelopes.json:13): CL3 (a) reads `.error.detail.path`."""
    return wsl_owned.RpcError({'code': code, 'detail': detail})


class FakeClose(FakeAgents):
    """Round 2 items 7 and 8: the product's designed close paths (crates/agents/src/actions.rs:402-540, S7-13 Fix D). The
    squash merge runs the automatic cleanup (cleanup_after_close): new output keeps the folder and branch, a
    failing one leaves cleanupError teardown_failed and a candidate, an initialized submodule is refused with
    worktree_has_submodules and kept. A discard whose teardown fails is refused with teardown_failed; the task stays open."""

    def __init__(self, root):
        super().__init__(root)
        self.branches, self.registered = set(), set()

    def project_dir(self, project_id):
        return self.root / ('P-SUB' if project_id == 'id-p-sub' else 'P-CL')

    def failing(self, project_id='id-p-cl'):
        toml = self.project_dir(project_id) / '.devbox' / 'devbox.toml'
        return toml.exists() and 'exit 3' in toml.read_text()

    def agents_create(self, params):
        agent_id = 'a%d' % (len(self.tasks) + 1)
        tree = self.root / (self.project_dir(params['projectId']).name + '-agents') / params['branch']
        self.tasks[agent_id] = {'id': agent_id, 'projectId': params['projectId'], 'state': 'preparing', 'worktreePath': str(tree),
                                'branch': 'agent/' + params['branch'], 'polls': 0, 'cleanupError': None, 'closedHow': None}
        self.branches.add('agent/' + params['branch'])
        self.registered.add(str(tree))
        return self.view(agent_id)

    def teardown(self, task):
        config = self.project_dir(task['projectId']) / '.devbox' / 'devbox.toml'
        if config.exists() and 's7-teardown.txt' in config.read_text():
            (Path(task['worktreePath']) / 's7-teardown.txt').write_text('s7\n')
        return not self.failing(task['projectId'])

    def remove(self, task):
        shutil.rmtree(task['worktreePath'])
        self.registered.discard(task['worktreePath'])
        self.branches.discard(task['branch'])

    def agents_discard_check(self, params):
        task = self.tasks[params['id']]
        present = (Path(task['worktreePath']) / 'sub' / '.git').exists()
        return {'headOid': 'h', 'unmergedCommits': 0, 'fingerprint': 'f', 'dirtyFiles': 1,
                'hasSubmodules': present, 'submodules': 'present' if present else 'none'}

    def agents_merge(self, params):
        task = self.tasks[params['id']]
        task.update(state='closed', closedHow='merged')
        if (Path(task['worktreePath']) / 'sub' / '.git').exists():
            task['cleanupError'] = json.dumps({'code': 'agents.worktree_has_submodules', 'detail': {'path': task['worktreePath']}})
        elif not self.teardown(task):
            task['cleanupError'] = json.dumps({'code': 'agents.teardown_failed', 'detail': {'index': 1, 'exit_code': 3}})
        elif (Path(task['worktreePath']) / 's7-teardown.txt').exists():
            task['cleanupError'] = json.dumps({'code': 'agents.worktree_dirty', 'detail': {'files': ['s7-teardown.txt']}})
        else:
            self.remove(task)
        return self.view(params['id'])

    def agents_discard(self, params):
        task = self.tasks[params['id']]
        task.update(state='review', toolExited=True)
        if not task.pop('awaitingConfirmation', False):
            if not self.teardown(task):
                raise daemon_error('agents.teardown_failed', {'index': 1, 'exit_code': 3})
            task['awaitingConfirmation'] = True
            raise daemon_error('agents.state_changed', {'head': 'h', 'base': 'h', 'unmerged': 0})
        task.update(state='closed', closedHow='discarded')
        self.remove(task)
        return self.view(params['id'])

    def agents_cleanup_candidates(self, params):
        closed = [t for t in self.tasks.values() if t['projectId'] == params['projectId'] and t['state'] == 'closed' and Path(t['worktreePath']).exists()]
        held = [t for t in closed if 'worktree_has_submodules' in (t['cleanupError'] or '')]
        free = [t for t in closed if t not in held and not (Path(t['worktreePath']) / 's7-teardown.txt').exists()]
        trees, branches = [t['worktreePath'] for t in free], [t['branch'] for t in free if t['branch'] in self.branches]
        return {'worktrees': trees, 'branches': branches, 'offBase': trees + branches, 'submodules': [t['worktreePath'] for t in held]}

    def agents_cleanup(self, params):
        for tree in params['worktrees']:
            task = next(t for t in self.tasks.values() if t['worktreePath'] == tree)
            if 'worktree_has_submodules' in (task['cleanupError'] or ''):
                raise daemon_error('agents.worktree_has_submodules', {'path': tree})
            if not self.teardown(task):
                raise daemon_error('agents.teardown_failed', {'index': 1, 'exit_code': 3})
            if (Path(tree) / 's7-teardown.txt').exists():
                raise daemon_error('agents.worktree_dirty', {'files': ['s7-teardown.txt']})
            self.remove(task)
        return {}

    def terminal_create(self, params):
        return {'id': 't-cl3'}

    def terminal_close(self, params):
        return {}

    def git(self, path, args):
        """git_owned in the test: the fake's own branch and worktree registry; `submodule update --init` initializes."""
        if args[:2] == ('branch', '--list'):
            return completed(args, args[2] + '\n' if args[2] in self.branches else '')
        if args[:2] == ('worktree', 'list'):
            return completed(args, ''.join('worktree %s\n\n' % t for t in sorted(self.registered) if Path(t).parent.name == Path(path).name + '-agents'))
        if 'submodule' in args and 'update' in args:
            (Path(path) / 'sub').mkdir()
            (Path(path) / 'sub' / '.git').write_text('gitdir: x\n')
        return completed(args)


RUN3_PI_ABOVE = [' Update Available'.ljust(50)]


RUN3_PI_TOP = [' New version 1.5.0 is available. Run pi update'.ljust(50), ' Changelog: https://pi.dev/changelog'.ljust(50), '─' * 200]


RUN3_ERROR = ' Error: opencode API error (400): {"type":"server_error","message":"Upstream request failed: Model is unavailable."}'.ljust(200)


RUN3_PI_TAIL = [RUN3_ERROR, '', RUN3_ERROR, '', RUN3_ERROR, '', ' ⠋ Retrying (3/3) in 8s... (escape to cancel)'.ljust(50), '',
                ' Muse Spark 1.3 Free | think:med | dir s7-cc0a73ba411e-2 | ⎇ agent/s7-cc0a73ba411e-2 ?1 | ◫ 31k/1.0M (3.0%) AC | LSP Active: marksman  ·   '
                'bg ⬆ v2.6.10 /bg-update ', '─' * 200, ' ' * 50, '─' * 200, ' pi-lens', ' ↳ Reply with OK and stop.', '']


RUN3_PI = RUN3_PI_TOP + [''] * (agents_live.CAPTURE_LINES - len(RUN3_PI_TOP) - len(RUN3_PI_TAIL)) + RUN3_PI_TAIL


def tmux_out(lines):
    """capture-pane's output: every line ends with a newline, so an empty last row stays a row."""
    return '\n'.join(lines) + '\n'
