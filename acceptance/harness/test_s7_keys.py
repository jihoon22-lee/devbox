import validate
from pathlib import Path
from unittest.mock import patch
import agents_live
import ast
import shutil
import tempfile
import unittest
from test_s7_agent_fakes import FakeClose
from test_s7_support import BASE, Fake, FakeClock, FakeTmux, NONCE, answers
import test_s7_trust
from test_s7_update_fakes import CodexTmux


class V101Keys(unittest.TestCase):
    """D2: nothing is typed right after a key, and a command's Enter needs the input row to be exactly the command."""

    def live(self, **tmux):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.clock = FakeClock()
        self.tmux = CodexTmux(self.clock, **tmux)
        self.m = {'nonce': NONCE, 'terminalIds': [], 'agents': {'a1': {'terminalIds': ['t2'], 'profile': 'codex'}}}
        self.pane = agents_live.Pane(lambda: self.m, answers(), NONCE, run=self.tmux, clock=self.clock)
        self.pane.begin('H2X-RESUME')
        return agents_live.Live(lambda method, params: {}, lambda: self.m, lambda *a, **k: None, Path(tmp.name), answers(), NONCE, self.pane, None,
                                clock=self.clock, home=Path(tmp.name))

    def test_the_fake_loses_the_first_character_right_after_escape(self):
        """The defect itself, on the raw tmux calls: Escape, then `/quit` 4 ms later arrives as `quit`."""
        self.live()
        self.tmux([*agents_live.TMUX, 'send-keys', '-t', '=t2:', 'Escape'])
        self.clock.now += 0.004
        self.tmux([*agents_live.TMUX, 'send-keys', '-t', '=t2:', '-l', '--', '/quit'])
        self.assertEqual(self.tmux.composer, 'quit')

    def test_text_after_escape_waits_for_the_pane(self):
        live = self.live()
        live.press('H2X-RESUME', 't2', 'Escape')
        self.assertEqual(self.pane.keyed, {})  # settled right after the key, before anything else can follow
        escaped = self.tmux.escaped
        self.assertGreaterEqual(self.clock.now - escaped, agents_live.KEY_SETTLE)
        self.assertTrue(live.command('H2X-RESUME', 't2', '/quit', 'codex'))
        self.assertEqual(self.tmux.submitted, ['/quit'])
        typed = next(t for t, sub, last in self.tmux.times if sub == 'send-keys' and last == '/quit')
        between = [sub for t, sub, last in self.tmux.times if escaped < t <= typed]
        self.assertGreaterEqual(typed - escaped, agents_live.KEY_SETTLE)
        self.assertGreaterEqual(between.count('capture-pane'), 2)  # two equal captures before the text
        self.assertEqual(live.data['H2X-RESUME'].get('noEcho'), None)

    def test_the_pane_settles_by_itself(self):
        """A caller that goes around Live (a direct pane.key or pane.paste) is covered too: the next text waits."""
        self.live()
        self.pane.key('t2', 'Escape')
        self.assertIn('t2', self.pane.keyed)
        self.pane.type_text('t2', '/quit')
        self.assertEqual((self.tmux.composer, self.pane.keyed), ('/quit', {}))
        self.assertEqual(self.pane.settles[-1]['after'], 'Escape')
        self.assertTrue(self.pane.settles[-1]['stable'])
        self.pane.paste('t2', '!')
        started = self.clock.now
        self.pane.key('t2', 'C-u')  # a key after a paste waits as well
        self.assertGreaterEqual(self.clock.now - started, agents_live.KEY_SETTLE)

    def test_a_lost_character_gets_no_enter(self):
        """If the first character is lost all the same (the window outlasts the settle), the row is `quit`: no Enter."""
        live = self.live(window=30.0)
        live.press('H2X-RESUME', 't2', 'Escape')
        self.assertFalse(live.command('H2X-RESUME', 't2', '/quit', 'codex'))
        self.assertEqual(self.tmux.submitted, [])
        self.assertNotIn('Enter', self.tmux.keys())
        data = live.data['H2X-RESUME']
        self.assertEqual((data['noEcho'], data['cleared']), (['/quit'], ['/quit']))
        self.assertEqual(data['inputRows'], [{'text': '/quit', 'before': CodexTmux.PLACEHOLDER, 'after': 'quit'}])
        self.assertEqual((self.tmux.keys()[-1], self.tmux.composer), ('C-u', ''))  # the harness's own residue is cleared

    def test_quit_on_top_of_a_leftover_is_not_submitted(self):
        """Run cc704e6f-282b323d: `quit` stayed in the composer, the next `/quit` made `quit/quit`, and the old check
        (the text anywhere in the last 60 lines) pressed Enter on it."""
        live = self.live(composer='quit')
        self.assertFalse(live.command('H2X-RESUME1S', 't2', '/quit', 'codex'))
        shown = [line for capture in live.data['H2X-RESUME1S']['captures'] for line in capture['lines']]
        self.assertTrue(any('/quit' in line and 'quit/quit' in line for line in shown))  # the old rule's condition (the text anywhere) did hold
        self.assertEqual(self.tmux.submitted, [])
        self.assertNotIn('Enter', self.tmux.keys())
        self.assertEqual(live.data['H2X-RESUME1S']['inputRows'][0]['after'], 'quit/quit')
        self.assertEqual(agents_live.input_echo(['\u203a /quit', '\u2022 old', '\u203a quit/quit', '  status'], 'codex', '/quit'), (False, 'quit/quit'))
        # After the clear the next command lands on an empty composer and is submitted as itself.
        self.assertTrue(live.command('H2X-RESUME1S', 't2', '/quit', 'codex'))
        self.assertEqual(self.tmux.submitted, ['/quit'])

    def test_enter_rule_needs_the_exact_input_row(self):
        self.live()
        pane, tmux = self.pane, self.tmux
        pane.capture('t2', 'codex')
        tmux.composer = 'quit'
        pane.type_text('t2', '/quit')  # composer: quit/quit
        pane.capture('t2', 'codex')
        with self.assertRaises(agents_live.Refused):
            pane.key('t2', 'Enter', 'command')
        self.assertEqual(tmux.submitted, [])
        tmux.composer = '/quit'  # the popup row above the composer starts with the marker too; the last marker row decides
        pane.capture('t2', 'codex')
        self.assertIn('\u203a /quit  exit Codex', pane.captured['t2'][1])
        pane.key('t2', 'Enter', 'command')
        self.assertEqual(tmux.submitted, ['/quit'])

    def test_a_stale_row_equal_to_the_command_gets_no_enter(self):
        """The last marker row already reads `/quit` before anything is typed (a transcript row that looks like the input
        row, or a draft), and the typing changes nothing on the screen: the row is no proof, so no Enter."""
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        clock, tmux = FakeClock(), FakeTmux()
        tmux.screen = '\u203a Reply with OK and stop.\n\u2022 OK\n\u203a /quit\n  status line\n'
        m = {'nonce': NONCE, 'terminalIds': [], 'agents': {'a1': {'terminalIds': ['t2'], 'profile': 'codex'}}}
        pane = agents_live.Pane(lambda: m, answers(), NONCE, run=tmux, clock=clock)
        pane.begin('H2')
        live = agents_live.Live(lambda method, params: {}, lambda: m, lambda *a, **k: None, Path(tmp.name), answers(), NONCE, pane, None, clock=clock,
                                home=Path(tmp.name))
        self.assertFalse(live.command('H2', 't2', '/quit', 'codex'))
        self.assertEqual([call for call in tmux.sent() if call[0] == 'send-keys' and call[-1] in agents_live.KEYS], [])  # no Enter, and no C-u on an unchanged row
        self.assertEqual(live.data['H2']['inputRows'], [{'text': '/quit', 'before': '/quit', 'after': '/quit'}])
        pane.capture('t2', 'codex')
        with self.assertRaises(agents_live.Refused):
            pane.key('t2', 'Enter', 'command')  # the pane's own rule refuses the same screen
        fresh = agents_live.Pane(lambda: m, answers(), NONCE, run=tmux, clock=clock)
        fresh.type_text('t2', '/quit')  # typed without a capture before it
        fresh.capture('t2', 'codex')
        with self.assertRaises(agents_live.Refused):
            fresh.key('t2', 'Enter', 'command')

    def test_input_row_rules(self):
        echo = agents_live.input_echo
        empty = ['\u276f ', '\u203a Ask Codex to do anything']  # the capture before the typing, for both markers
        self.assertEqual(echo(['\u276f /exit                    Exit the CLI', '  /context', '\u2500' * 20, '\u276f /exit', '\u2500' * 20], 'claude', '/exit', empty),
                         (True, '/exit'))
        self.assertEqual(echo(['\u276f /exit', '\u276f /exit   Exit the CLI'], 'claude', '/exit', empty)[0], False)  # the list row is last: unknown layout, no Enter
        self.assertEqual(echo(['\u2502 \u203a /feedback \u2502'], 'codex', '/feedback', empty), (True, '/feedback'))
        self.assertEqual(echo(['nothing here'], 'codex', '/quit', empty), (False, None))
        self.assertEqual(echo(['\u203a !echo s7'], 'codex', '!echo s7', empty)[0], True)
        # The row before the typing: none known, or already the command, never justifies an Enter.
        self.assertEqual(echo(['\u203a /quit'], 'codex', '/quit'), (False, '/quit'))
        self.assertEqual(echo(['\u203a /quit'], 'codex', '/quit', ['\u2022 old', '\u203a /quit']), (False, '/quit'))
        self.assertEqual(echo(['\u203a echo s7'], 'codex', '!echo s7', ['\u203a echo s7'])[0], False)  # either form of a `!` command
        self.assertEqual(echo(['\u203a /quit'], 'codex', '/quit', ['no marker row at all']), (True, '/quit'))
        self.assertEqual(agents_live.echo_forms("!env | grep '^DEVBOX_'"), {"!env | grep '^DEVBOX_'", "env | grep '^DEVBOX_'"})
        # No known marker (opencode, pi): one more whole line equals the text than before, and the text is inside no other text.
        before = ['  some transcript', '']
        self.assertEqual(echo(['  some transcript', '\u2503  /exit', '\u2503'], 'opencode', '/exit', before), (True, '/exit'))
        self.assertEqual(echo(['  /exit    Exit the app', '\u2503  /exit'], 'opencode', '/exit', before)[0], True)  # a list row for the command
        self.assertEqual(echo(['\u2192 /quit   Quit pi', '/quit'], 'pi', '/quit', before)[0], True)
        self.assertEqual(echo(['\u2503  /exit'], 'opencode', '/exit', None)[0], False)  # no capture before the text
        self.assertEqual(echo(['\u2503  exit/exit'], 'opencode', '/exit', before), (False, 'exit/exit'))
        self.assertEqual(echo(['\u2503  /exit/exit'], 'opencode', '/exit', before)[0], False)
        self.assertEqual(echo(['/quit', '\u2503  quit'], 'pi', '/quit', ['/quit'])[0], False)  # an old line, and the composer lost a character
        self.assertEqual(echo(["\u2503  env | grep '^DEVBOX_'"], 'opencode', "!env | grep '^DEVBOX_'", before)[0], True)
        self.assertTrue(agents_live.shell_echo(['u@h:~/p$ git worktree remove --force \'/f/y\''], "git worktree remove --force '/f/y'"))
        for lines in (['$ git worktree remove --force \'/f/y\'', 'error'], ['$ x', "git worktree remove --force '/f/y' && rm"],
                      ["$ git worktree remove --force '/f/y'", "$ git worktree remove --force '/f/y'"], [],
                      ["git worktree remove --force '/f/y'", "git worktree remove --force '/f/y'", "$ git worktree remove --force '/f/y'"],
                      ["$ git worktree remove --force '/f/y'git worktree remove --force '/f/y'"]):
            self.assertFalse(agents_live.shell_echo(lines, "git worktree remove --force '/f/y'"), lines)
        # Text that arrived before the prompt: the terminal echoed it once, then the shell shows it after its prompt.
        self.assertTrue(agents_live.shell_echo(["git worktree remove --force '/f/y'", "u@h:~/p$ git worktree remove --force '/f/y'", ''],
                                               "git worktree remove --force '/f/y'"))
        self.assertTrue(agents_live.shell_ready(['u@h:~/p$ '], ['u@h:~/p$ ']))
        for previous, lines in ((None, ['u@h:~/p$ ']), ([''], ['u@h:~/p$ ']), (['', ''], ['', ''])):
            self.assertFalse(agents_live.shell_ready(previous, lines))

    def test_settle_is_bounded_on_a_screen_that_never_rests(self):
        self.live(spinner=True)
        self.pane.key('t2', 'Escape')
        sent = self.clock.now
        lines = self.pane.settle('t2', 'codex')
        self.assertIsNotNone(lines)
        waited = self.clock.now - sent
        self.assertGreaterEqual(waited, agents_live.KEY_SETTLE_MAX)
        self.assertLess(waited, agents_live.KEY_SETTLE_MAX + 2 * agents_live.POLL + 0.01)
        self.assertEqual((self.pane.settles[-1]['stable'], self.pane.keyed), (False, {}))
        self.assertIsNone(self.pane.settle('t2'))  # nothing waits any more

    def test_a_stop_screen_during_the_settle_ends_the_keys(self):
        self.live()
        self.pane.key('t2', 'Escape')
        self.tmux.transcript.append('Update available! Run codex update')
        with self.assertRaises(agents_live.StopPrompt):
            self.pane.type_text('t2', '/quit')
        self.assertEqual(self.tmux.composer, '')
        with self.assertRaises(agents_live.Refused):
            self.pane.type_text('t2', '/quit')

    def test_no_row_types_or_enters_around_the_guard(self):
        """Every typed command's Enter goes through Live.command, and CL3's through the pane's rule on a capture."""
        tree = ast.parse('\n'.join((BASE / file).read_text() for file in validate.AGENT_MODULES))
        calls = [node for node in ast.walk(tree) if isinstance(node, ast.Call) and isinstance(node.func, ast.Attribute) and node.func.attr == 'press'
                 and len(node.args) >= 4 and isinstance(node.args[3], ast.Constant) and node.args[3].value == 'command']
        self.assertEqual([call.lineno for call in calls if not any(isinstance(f, ast.FunctionDef) and f.name == 'command' and f.lineno <= call.lineno <= f.end_lineno
                                                                   for f in ast.walk(tree))], [])
        cl3 = (BASE / 'daemon_close_rows.py').read_text()
        self.assertLess(cl3.index("self.pane.enter_allowed(tid, 'command')"), cl3.index("self.pane.key(tid, 'Enter', 'command')"))

    def test_cl3_types_only_after_the_shell_prompt(self):
        """The command is typed once the new terminal shows a prompt on two captures in a row, not into an empty pane."""
        events, screens = [], [[''], [''], ['u@h:~/p$ '], ['u@h:~/p$ ']]
        holder = {}

        def capture(tid, tool=None):
            lines = screens.pop(0) if len(screens) > 1 else screens[0]
            events.append(('capture', list(lines)))
            return lines

        def enter(tid, key, rule=None, project=None):
            events.append(('key', key))
            holder['daemon'].registered.discard(holder['tree'])
            shutil.rmtree(holder['tree'])
        pane = Fake(begin=lambda case: None, type_text=lambda tid, text, cl3_folder=None: events.append(('type', text)), key=enter, capture=capture,
                    enter_allowed=lambda tid, rule: True)
        original = FakeClose.agents_create

        def create(self, params):
            reply = original(self, params)
            holder.update(daemon=self, tree=reply['worktreePath'])
            return reply
        helper = test_s7_trust.FixR2ClRows('test_cl3_keeps_its_folder_for_the_refusal')
        try:
            with patch.object(FakeClose, 'agents_create', create):
                daemon, row, root = helper.run_rows('cl3', pane=pane)
        finally:
            helper.doCleanups()
        typed = next(i for i, event in enumerate(events) if event[0] == 'type')
        self.assertEqual([event for event in events[:typed]][-2:], [('capture', ['u@h:~/p$ ']), ('capture', ['u@h:~/p$ '])])
        self.assertGreaterEqual(typed, 4)  # the two empty captures did not count as a prompt
        self.assertEqual(events[-1], ('key', 'Enter'))
        self.assertEqual((row['shell']['echoed'], row['parts']['b']), (True, True))

    def test_cl3_without_the_echo_presses_no_enter(self):
        typed = []
        pane = Fake(begin=lambda case: None, type_text=lambda tid, text, cl3_folder=None: typed.append(text), key=lambda *a, **k: typed.append('key'),
                    capture=lambda tid, tool=None: ['u@h:~/p$ '], enter_allowed=lambda tid, rule: False)
        helper = test_s7_trust.FixR2ClRows('test_cl3_keeps_its_folder_for_the_refusal')
        try:
            daemon, row, root = helper.run_rows('cl3', pane=pane)
        finally:
            helper.doCleanups()
        self.assertEqual(len(typed), 1)  # the command was typed, and no key followed
        self.assertEqual((row['shell']['typed'], row['shell']['echoed'], row['shell']['folderExists']), (True, False, True))
        self.assertEqual((row['status'], row['parts']['b']), ('FAIL', False))
