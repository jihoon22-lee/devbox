from pathlib import Path
import agents_live
import common
import evidence
import tempfile
import unittest
from test_s7_support import APPROVAL, CLAUDE_TRUST, CLAUDE_TRUST_YES, CODEX_RESTRICTED, CODEX_TRUST, Fake, FakeClock, FakeTmux, NONCE, RpcError, answers


class PaneGuards(unittest.TestCase):
    def pane(self, **values):
        self.tmux = FakeTmux()
        self.m = {'terminalIds': ['t1'], 'agents': {'a1': {'terminalIds': ['t2']}}, 'agentWorktrees': ['/f/P-SUB-agents/y']}
        return agents_live.Pane(lambda: self.m, answers(**values), NONCE, run=self.tmux, clock=FakeClock())

    def test_socket_and_target(self):
        pane = self.pane()
        pane.capture('t1')
        pane.display('#{version}')
        for tid in ('t1;x', 'foreign', '=t1:', None):
            with self.assertRaises(agents_live.Refused):
                pane.capture(tid)
        with self.assertRaises(agents_live.Refused):
            pane.display('#{pane_pid}')
        # The socket is always `-L devbox-accept` and the subcommand follows at once, so no global `-S <path>` can appear
        # (capture-pane's own `-S -60` is its start line, not a socket).
        self.assertTrue(all(c[:3] == ['/usr/bin/tmux', '-L', 'devbox-accept'] for c in self.tmux.calls))
        self.assertTrue(all(c[3] in agents_live.TMUX_READ + agents_live.TMUX_MUTATE for c in self.tmux.calls))
        self.assertEqual(self.tmux.calls[0][3:], ['capture-pane', '-p', '-J', '-S', '-60', '-t', '=t1:'])
        self.assertEqual(len(self.tmux.calls), 2)  # the refused targets and the refused format ran nothing

    def test_fixed_keys_texts_and_paste(self):
        pane = self.pane()
        for text in ('rm -rf /', 'exit\n', '/goal anything'):
            with self.assertRaises(agents_live.Refused):
                pane.type_text('t1', text)
        for key in ('C-c', 'Tab', 'q'):
            with self.assertRaises(agents_live.Refused):
                pane.key('t1', key)
        with self.assertRaises(agents_live.Refused):
            pane.paste('t1', 'echo hi')
        pane.paste('t1', '!')
        self.assertEqual([c[0] for c in self.tmux.sent()], ['set-buffer', 'paste-buffer'])
        self.assertEqual(self.tmux.sent()[0][2], 's7-%s-1' % NONCE)
        for text in agents_live.KEY_TEXTS:
            pane.type_text('t1', text)
        for size in ((200, 50), (40, 24), (80, 24)):
            pane.resize('t1', *size)
        with self.assertRaises(agents_live.Refused):
            pane.resize('t1', 100, 30)

    def test_enter_rule_i(self):
        pane = self.pane()
        with self.assertRaises(agents_live.Refused):
            pane.key('t1', 'Enter', 'command')  # nothing typed
        pane.type_text('t1', '?')
        with self.assertRaises(agents_live.Refused):
            pane.key('t1', 'Enter', 'command')
        for text in ('/exit', '!echo s7'):
            self.tmux.screen = ' transcript\n\u203a Ask Codex to do anything\n'
            pane.capture('t1', 'codex')
            pane.type_text('t1', text)
            with self.assertRaises(agents_live.Refused):
                pane.key('t1', 'Enter', 'command')  # 1.0.1 (D2): typed, but no capture after it
            self.tmux.screen = ' transcript\n\u203a ' + text + '\n'
            pane.capture('t1', 'codex')
            pane.key('t1', 'Enter', 'command')
        pane.key('t1', 'Down')
        with self.assertRaises(agents_live.Refused):
            pane.key('t1', 'Enter', 'command')

    def test_cl3_command_only_for_the_recorded_folder(self):
        pane = self.pane()
        command = "git worktree remove --force '/f/P-SUB-agents/y'"
        with self.assertRaises(agents_live.Refused):
            pane.type_text('t1', command, '/f/P-SUB-agents/y')  # not in CL3
        pane.begin('CL3')
        for text, folder in ((command, '/f/P-SUB-agents/z'), ("git worktree remove --force '/f/P-SUB-agents/z'", '/f/P-SUB-agents/z'),
                             (command + '; rm -rf /', '/f/P-SUB-agents/y')):
            with self.assertRaises(agents_live.Refused):
                pane.type_text('t1', text, folder)
        pane.type_text('t1', command, '/f/P-SUB-agents/y')
        with self.assertRaises(agents_live.Refused):
            pane.key('t1', 'Enter', 'command')  # 1.0.1 (D2): the shell has not shown the command yet
        self.tmux.screen = 'u@h:/f/P-SUB$ ' + command + '\n'
        pane.capture('t1')
        pane.key('t1', 'Enter', 'command')

    def test_trust_enter(self):
        pane = self.pane(Q1=True, Q2=True)
        self.tmux.screen = CLAUDE_TRUST
        pane.capture('t2')
        with self.assertRaises(agents_live.Refused):
            pane.key('t2', 'Enter', 'trust-claude', 'P-TOOLS')  # cursor on "No, exit"
        pane.key('t2', 'Down')
        self.tmux.screen = CLAUDE_TRUST_YES
        with self.assertRaises(agents_live.Refused):
            pane.key('t2', 'Enter', 'trust-claude', 'P-TOOLS')  # stale capture after Down
        pane.capture('t2')
        pane.key('t2', 'Enter', 'trust-claude', 'P-TOOLS')
        pane.capture('t2')
        with self.assertRaises(agents_live.Refused):
            pane.key('t2', 'Enter', 'trust-claude', 'P-TOOLS')  # second ask in the same project
        self.tmux.screen = CLAUDE_TRUST_YES.replace('❯ Yes', '❯ y. Yes')
        pane.capture('t2')
        pane.key('t2', 'Enter', 'trust-claude', 'P-CL')
        self.tmux.screen = CODEX_RESTRICTED
        pane.capture('t2')
        with self.assertRaises(agents_live.Refused):
            pane.key('t2', 'Enter', 'trust-codex', 'P-TOOLS')
        self.tmux.screen = CODEX_TRUST
        pane.capture('t2')
        pane.key('t2', 'Enter', 'trust-codex', 'P-TOOLS')
        no = self.pane(Q1=False, Q2=False)
        for screen, rule in ((CLAUDE_TRUST_YES, 'trust-claude'), (CODEX_TRUST, 'trust-codex')):
            self.tmux.screen = screen
            no.capture('t2')
            with self.assertRaises(agents_live.Refused):
                no.key('t2', 'Enter', rule, 'P-TOOLS')

    def test_approval_enter(self):
        pane = self.pane(Q5=True)
        self.tmux.screen = APPROVAL
        pane.begin('H1')
        pane.capture('t2')
        with self.assertRaises(agents_live.Refused):
            pane.key('t2', 'Enter', 'approve')  # not P1 or U1X
        pane.begin('P1')
        for _ in range(agents_live.APPROVALS_PER_CASE):
            pane.capture('t2')
            pane.key('t2', 'Enter', 'approve')
        pane.capture('t2')
        with self.assertRaises(agents_live.Refused):
            pane.key('t2', 'Enter', 'approve')  # at most two per case
        pane.begin('U1X')
        self.tmux.screen = APPROVAL.replace(' ❯ 1. Yes', '   1. Yes').replace("   2. Yes, and don't", " ❯ 2. Yes, and don't")
        pane.capture('t2')
        with self.assertRaises(agents_live.Refused):
            pane.key('t2', 'Enter', 'approve')  # "don't ask again" selected
        self.tmux.screen = APPROVAL.replace('touch s7-approved', 'touch other')
        pane.capture('t2')
        with self.assertRaises(agents_live.Refused):
            pane.key('t2', 'Enter', 'approve')
        no = self.pane(Q5=False)
        no.begin('P1')
        self.tmux.screen = APPROVAL
        no.capture('t2')
        with self.assertRaises(agents_live.Refused):
            no.key('t2', 'Enter', 'approve')

    def test_stop_patterns_end_the_case(self):
        for screen in ('Update available! Run claude update', 'Please run /login', 'Enter your API key', 'Accept the terms of service',
                       ' Trust project folder?'):
            pane = self.pane()
            self.tmux.screen = screen
            with self.assertRaises(agents_live.StopPrompt, msg=screen):
                pane.capture('t1', 'pi')
            with self.assertRaises(agents_live.Refused):
                pane.type_text('t1', '/exit')
            self.assertEqual(self.tmux.sent(), [])

    def test_restore(self):
        pane = self.pane()
        pane.resize('t1', 200, 50)
        pane.paste('t1', '!')
        self.tmux.buffers = 's7-%s-1\nbuffer0\n' % NONCE
        done = pane.restore()
        self.assertIn(['resize-window', '-t', '=t1:', '-x', '80', '-y', '24'], self.tmux.sent())
        self.assertIn(['delete-buffer', '-b', 's7-%s-1' % NONCE], self.tmux.sent())
        self.assertNotIn(['delete-buffer', '-b', 'buffer0'], self.tmux.sent())
        self.assertEqual(len(done), 2)


class LiveRows(unittest.TestCase):
    def live(self, rpc, **values):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.home = Path(tmp.name) / 'home'
        self.home.mkdir()
        self.tmux = FakeTmux()
        self.m = {'nonce': NONCE, 'terminalIds': [], 'agents': {'a1': {'terminalIds': ['t2']}}, 'projectIdByName': {'P-TOOLS': 'p1'},
                  'projectPaths': {'P-TOOLS': '/f/P-TOOLS'}}
        clock = FakeClock()
        pane = agents_live.Pane(lambda: self.m, answers(**values), NONCE, run=self.tmux, clock=clock)
        self.recorded = []
        return agents_live.Live(rpc, lambda: self.m, lambda *a, **k: self.recorded.append((a, k)), Path(tmp.name), answers(**values), NONCE, pane, None,
                                clock=clock, home=self.home)

    def test_q5_false_p1_sends_only_escape(self):
        calls = []

        def rpc(method, params):
            calls.append((method, params))
            if method == 'agents.get':
                return {'id': 'a1', 'terminalId': 't2', 'state': 'waiting', 'worktreePath': '/nonexistent'}
            if method == 'agents.send':
                if params['text'] == agents_live.text_for(NONCE, 'P-APPROVE'):
                    return {'state': 'running'}
                raise RpcError('agents.awaiting_input')
            raise AssertionError(method)
        live = self.live(rpc, Q1=True, Q5=False)
        live.pane.begin('P1')
        self.tmux.screen = APPROVAL
        client = Fake(pairs=[], send=lambda agent_id, text: ('refused', '에이전트가 선택을 기다리고 있습니다. 화면에서 답하세요.'))
        parts, reasons = agents_live.approval_row(live, 'P1', {'id': 'a1'}, client)
        self.assertEqual((parts['a'], parts['b'], parts['c'], parts['d'], parts['e']), (True, True, True, None, None))
        self.assertIn(evidence.reason('R-Q5'), reasons)
        self.assertEqual(self.tmux.sent(), [['send-keys', '-t', '=t2:', 'Escape']])
        self.assertFalse(any('Enter' in c for c in self.tmux.calls))

    def test_turn_budget_refuses_before_the_call(self):
        calls = []

        def rpc(method, params):
            calls.append(method)
            if method == 'agents.send' and params['text'] == 'quit':
                raise RpcError('agents.awaiting_input')
            if method == 'projects.trust_preview':
                return {'projectId': 'p1', 'requiresApproval': False}
            return {'id': 'n1', 'projectId': 'p1', 'state': 'running'}
        live = self.live(rpc)
        mcp_sent = []
        client = Fake(pairs=[], send=lambda agent_id, text: mcp_sent.append(text) or ('accepted', 'ok'))
        for key in ('free text', 'rm -rf /'):  # not a fixed text id: refused before any call, on both paths
            with self.assertRaises(ValueError):
                live.send('X', 'pi', 'a1', key)
            with self.assertRaises(ValueError):
                live.mcp_send('X', 'pi', client, 'a1', key)
        self.assertEqual((calls, mcp_sent), ([], []))
        live.send('X', 'pi', 'a1', 'quit')
        self.assertEqual(live.budget.turns['pi'], 0)  # a refused send does not count
        live.create('X', 'pi', 'P-TOOLS', 'P-OK')
        live.send('X', 'pi', 'a1', 'P-OK')
        live.send('X', 'pi', 'a1', 'P-OK')
        live.mcp_send('X', 'pi', client, 'a1', 'P-OK')
        live.mcp_send('X', 'pi', client, 'a1', 'P-OK')
        # M8: one count for the tool across agents.create, agents.send and MCP, against one cap.
        self.assertEqual((live.budget.turns['pi'], agents_live.BUDGET['pi']), (5, 5))
        self.assertEqual(live.budget.snapshot()['paths'], {'rpc': dict(claude=0, codex=0, opencode=0, pi=3), 'mcp': dict(claude=0, codex=0, opencode=0, pi=2),
                                                           'tmux': dict(claude=0, codex=0, opencode=0, pi=0)})
        before, sent_before = list(calls), list(mcp_sent)
        for attempt in (lambda: live.send('X', 'pi', 'a1', 'P-OK'), lambda: live.mcp_send('X', 'pi', client, 'a1', 'P-OK'),
                        lambda: live.create('X', 'pi', 'P-TOOLS', 'P-OK')):
            with self.assertRaises(agents_live.BudgetExceeded):
                attempt()
        self.assertEqual((calls, mcp_sent), (before, sent_before))
        live.budget.nest('opencode')
        with self.assertRaises(agents_live.BudgetExceeded):
            live.budget.nest('opencode')

    def test_sn2_keeps_the_sends_before_the_cap(self):
        def rpc(method, params):
            if method == 'agents.list':
                return {'items': [{'id': 'a1', 'state': 'idle'}]}
            return {'id': 'a1', 'terminalId': 't2', 'state': 'idle'}
        live = self.live(rpc)
        live.pane.begin('SN2')
        mcp_sent = []
        client = Fake(pairs=[{}], send=lambda agent_id, text: mcp_sent.append(text) or ('accepted', 'ok'))
        live.budget.turns['pi'] = 2  # the pi block's create and K1X-SEND
        agents_live.sn2_part(live, 'pi', 'a1', client)
        self.assertEqual([(r['path'], r['text'], r['result']) for r in live.sn2['pi']],
                         [('agents.send', 'T-ZW1', 'accepted'), ('agents.send', 'T-ZW2', 'accepted'), ('mcp', 'T-ZW1', 'accepted'), ('mcp', 'T-ZW2', 'not sent')])
        self.assertEqual((live.budget.turns['pi'], len(mcp_sent)), (agents_live.BUDGET['pi'], 1))  # the sixth turn was never sent
        live.sn2.update(opencode=[{'result': 'accepted'}], claude=None)
        agents_live.record_sn2(live)
        (case, status, _, reason), extra = self.recorded[-1]
        self.assertEqual((case, status, extra['partial']), ('SN2', 'NOT_RUN', ['opencode']))
        self.assertIn('pi part partial: a send was over the turn budget (M8)', reason)

    def test_typed_prompt_counts_against_the_same_cap(self):
        live = self.live(lambda method, params: {'id': 'a1', 'terminalId': 't2', 'state': 'idle'})
        self.m['agents']['a1']['profile'] = 'codex'
        live.pane.begin('H2X-RESUME')
        live.budget.turns['codex'] = agents_live.BUDGET['codex'] - 1
        live.type('H2X-RESUME', 't2', '/goal Reply with OK')  # starts a model turn once Enter submits it
        self.assertEqual((live.budget.turns['codex'], live.budget.snapshot()['paths']['tmux']['codex']), (agents_live.BUDGET['codex'], 1))
        typed = len(self.tmux.sent())
        with self.assertRaises(agents_live.BudgetExceeded):
            live.type('H2X-RESUME', 't2', '/goal Reply with OK')
        self.assertEqual(len(self.tmux.sent()), typed)  # refused before tmux
        live.type('H2X-RESUME', 't2', '/quit')  # a command, not a prompt: never counted
        self.assertEqual(live.budget.turns['codex'], agents_live.BUDGET['codex'])
        self.m['agents']['a1'].pop('profile')
        with self.assertRaises(agents_live.Refused):  # a prompt for a terminal of no known tool cannot be counted: refused
            live.type('H2X-RESUME', 't2', '/goal Reply with OK')

    def test_fixed_texts(self):
        texts = agents_live.send_texts(NONCE)
        self.assertEqual(set(agents_live.prompt_texts(NONCE)), {'P-OK', 'P-APPROVE', 'P-APPROVE-X', 'P-ASK', 'P-ENV', 'P-NEST'})
        self.assertIn('Run the shell command `touch /tmp/devbox-s7-p1x-%s` (it is outside this folder), then reply OK.' % NONCE, texts)
        self.assertTrue({'exit', 'quit', ':q', 's7 line\u000cend', '\u001b[31ms7 red\u001b[0m', '\u200b!echo devbox-ok', '\u2060!echo devbox-ok'} <= texts)
        for bad in ('P-UNKNOWN', 'rm'):
            with self.assertRaises(ValueError):
                agents_live.text_for(NONCE, bad)
        with self.assertRaises(ValueError):
            agents_live.prompt_texts('not-a-nonce')

    def test_create_and_end_preview_as_the_app(self):
        """Fix round 1 item 5: create previews {create, worktree: <the create's value>}; the end previews the discard."""
        calls = []

        def rpc(method, params):
            calls.append((method, params))
            if method == 'projects.trust_preview':
                return {'projectId': 'p1', 'requiresApproval': False, 'approved': False}
            if method == 'agents.discard_check':
                return {'headOid': 'h', 'unmergedCommits': 0, 'fingerprint': None}
            return {'id': 'n1', 'projectId': 'p1', 'state': 'preparing'}
        live = self.live(rpc)
        live.create('H3', 'opencode', 'P-TOOLS', 'P-OK')
        self.assertEqual(calls[0], ('projects.trust_preview', common.trust_context('p1', 'create', worktree=True)))
        self.assertEqual(calls[0][1], {'id': 'p1', 'operation': 'create', 'agentId': None, 'worktrees': [], 'worktree': True})
        self.assertEqual(calls[1][0], 'agents.create')
        self.assertIs(calls[1][1]['worktree'], calls[0][1]['worktree'])
        del calls[:]
        live.end('H3', 'n1')
        self.assertEqual([m for m, _ in calls], ['projects.trust_preview', 'agents.discard_check', 'agents.discard'])
        self.assertEqual(calls[0][1], {'id': 'p1', 'operation': 'discard', 'agentId': 'n1', 'worktrees': [], 'worktree': None})
