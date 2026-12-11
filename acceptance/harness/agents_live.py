"""Codex, upgrade and cross-tool acceptance rows."""
import json
import os
import re
from agent_inputs import (
    SHELL_ECHO,
    APPROVALS_PER_CASE, BUDGET, BudgetExceeded, CAPTURE_LINES, COMMAND_SETTLE, END_LINE, KEYS, KEY_SETTLE,
    KEY_SETTLE_MAX, KEY_TEXTS, POLL, Refused, STOP_PATTERNS, STOP_WIDTH, StopPrompt, TIMEOUTS, TMUX,
    TMUX_MUTATE, TMUX_READ, TOOLS, approval_shown, bounded, echo_forms, input_echo, prompt_texts, redact,
    send_texts, shell_echo, shell_ready, stop_evidence, text_for,
)
from agent_observations import conclude, h_checks, live_reason, row_text, run_block, sn2_part, waiting_checks, went
from agent_pane import Pane, start_script_binary, trust_probe
from agent_session import Live
from agent_shell_rows import opencode_block, pi_block
from agent_trust_rows import (
    accept_trust, approval_row, claude_block, run_q_block, screen_text, trust_row, trust_screen,
)
from common import dump, redact_json, redact_text, require_lock, run_checked
from pathlib import Path


# --- codex: H2 추가, then with Q2 H2 and the remaining H2 추가 rows, P1 추가, SN2 codex part. -------------
CODEX_SCREENS = (('rename', ['/rename'], re.compile(r'(?i)\brename\b')),
                 ('statusline', ['/statusline'], re.compile(r'Configure Status Line')),
                 ('experimental', ['/experimental'], re.compile(r'Experimental features')),
                 ('keymap', ['/keymap'], re.compile(r'(?m)^\s*Keymap\s*$')),
                 ('question', 'P-ASK', re.compile(r'(?m)^\s*\d+ of \d+\s*$')),
                 ('resume-picker', ['/resume'], re.compile(r'Resume a previous session')),
                 ('inline-history', ['C-t'], re.compile(r'T R A N S C R I P T')))


def codex_block(live, selected, client):
    state = {}

    def trust(live, tasks):
        config_before = live.codex_config_sha256()  # N2: before agents.create, so the hash covers the whole task
        task = live.create('H2X-TRUST', 'codex', 'P-TOOLS', 'P-OK')
        tasks.append(task['id'])
        state['task'] = task
        trust_row(live, 'H2X-TRUST', 'codex', task, client, state, config_before=config_before)

    def main(live, case, tasks):
        if 'task' not in state:
            state['task'] = live.create(case, 'codex', 'P-TOOLS', 'P-OK')
            tasks.append(state['task']['id'])
        if 'launch' not in state:
            tid = live.terminal(state['task']['id'])
            lines = live.capture(case, tid, 'codex')
            if trust_screen('codex', lines):
                accept_trust(live, case, 'codex', tid, 'P-TOOLS')
            state['launch'], _ = live.watch(case, state['task']['id'], ('idle',), TIMEOUTS['turn'], 'codex')
        return state['task']

    def h2(live, tasks):
        task = main(live, 'H2', tasks)
        conclude(live, 'H2', h_checks(live, 'H2', 'codex', task, state['launch']), [live_reason('R-TOAST')])

    def exit_tool(live, case, task):
        tid = live.terminal(task['id'])
        if not live.command(case, tid, '/quit', 'codex'):
            return False
        ended, _ = live.wait_pane(case, tid, lambda ls: any(END_LINE in line for line in ls), TIMEOUTS['endLine'], 'codex')
        return ended is not None

    def resume_goal(live, tasks):
        task = main(live, 'H2X-RESUME', tasks)
        tid = live.terminal(task['id'])
        sent = live.command('H2X-RESUME', tid, '/goal Reply with OK', 'codex')
        lines = None
        if sent:
            lines, _ = live.wait_pane('H2X-RESUME', tid, lambda ls: bool(re.search(r'(?i)goal', screen_text(ls[-12:]))), TIMEOUTS['screen'], 'codex')
        if lines is None or re.search(r'(?i)unknown command|unrecognized command', '\n'.join(lines)):
            live.finish('H2X-RESUME', 'NOT_RUN', row_text('H2X-RESUME.nogoal'))
            return
        live.press('H2X-RESUME', tid, 'Escape')
        if not exit_tool(live, 'H2X-RESUME', task):
            live.finish('H2X-RESUME', 'NOT_RUN', 'codex did not end on /quit within 10 s; the resume was not checked')
            return
        resumed = live.rpc('agents.resume', {'id': task['id']})
        tid = resumed.get('terminalId') or live.terminal(task['id'])
        live.pane.resize(tid, 200, 50)
        box, _ = live.wait_pane('H2X-RESUME', tid, lambda ls: 'Resume paused goal?' in '\n'.join(ls), TIMEOUTS['screen'], 'codex')
        parts = {'a': True}
        live.put('H2X-RESUME', 'box', box is not None)
        if box is not None:
            text = '\n'.join(box)
            live.put('H2X-RESUME', 'choices', bool(re.search('Resume goal', text)) and bool(re.search('Leave paused', text)))
            checks = waiting_checks(live, 'H2X-RESUME', 'codex', task['id'], tid, client, bound=TIMEOUTS['trustAttention'])
            parts['b'] = all(checks.values())
        live.pane.resize(tid, 80, 24)
        live.press('H2X-RESUME', tid, 'Escape')
        conclude(live, 'H2X-RESUME', parts, [] if box is not None else ["The 'Resume paused goal?' box did not appear; (b) was not checked"])

    def resume_send(live, tasks):
        task = main(live, 'H2X-RESUME1S', tasks)
        if not exit_tool(live, 'H2X-RESUME1S', task):
            live.finish('H2X-RESUME1S', 'NOT_RUN', 'codex did not end on /quit within 10 s')
            return
        live.rpc('agents.resume', {'id': task['id']})
        returned = live.clock.monotonic()
        sent = live.send('H2X-RESUME1S', 'codex', task['id'], 'P-OK')
        gap = round((live.clock.monotonic() - returned) * 1000 - sent['ms'])
        tid = live.terminal(task['id'])
        text = text_for(live.nonce, 'P-OK')
        where = {}
        for mark in (5, 30):
            live.clock.sleep(max(0.0, returned + mark - live.clock.monotonic()))
            lines = live.capture('H2X-RESUME1S', tid, 'codex')
            where[str(mark)] = ('input' if any(text in line for line in lines[-4:]) else 'submitted' if any(text in line for line in lines) else 'lost')
        rows, _ = live.watch('H2X-RESUME1S', task['id'], ('idle',), TIMEOUTS['turn'], 'codex')
        live.put('H2X-RESUME1S', 'record', {'msResumeToSend': gap, 'send': sent['result'], 'code': sent.get('code'), 'where': where})
        conclude(live, 'H2X-RESUME1S', {'recorded': gap <= 1000}, [] if gap <= 1000 else ['The send left later than 1 s after the resume'],
                 record_only=True)

    def feedback(live, tasks):
        task = main(live, 'H2X-FEEDBACK', tasks)
        tid = live.terminal(task['id'])
        sent = live.command('H2X-FEEDBACK', tid, '/feedback', 'codex')
        lines = None
        if sent:
            lines, _ = live.wait_pane('H2X-FEEDBACK', tid, lambda ls: bool(re.search(r'(?i)feedback|Tell us more', screen_text(ls))), TIMEOUTS['screen'], 'codex')
        if lines is None:
            live.finish('H2X-FEEDBACK', 'NOT_RUN', row_text('H2X-FEEDBACK.noscreen'))
            return
        checks = waiting_checks(live, 'H2X-FEEDBACK', 'codex', task['id'], tid, client)
        live.press('H2X-FEEDBACK', tid, 'Escape')
        back, _ = live.wait_pane('H2X-FEEDBACK', tid, lambda ls: not re.search(r'Tell us more', screen_text(ls)), TIMEOUTS['screen'], 'codex')
        conclude(live, 'H2X-FEEDBACK', {'a': True, 'b': checks['send'] and checks['mcp'] and checks['input0'], 'c': back is not None}, [])

    def screens(live, tasks):
        task = main(live, 'H2X-SCREENS', tasks)
        start_hash = live.codex_config_sha256()
        rows, missing = [], []
        for name, opener, pattern in CODEX_SCREENS:
            if name == 'experimental' and any(r['screen'] == 'statusline' and r['opened'] for r in rows):
                continue
            tid = live.terminal(task['id'])
            sent = True
            if opener == 'P-ASK':
                live.send('H2X-SCREENS', 'codex', task['id'], 'P-ASK')
            elif opener[0].startswith('/'):
                sent = live.command('H2X-SCREENS', tid, opener[0], 'codex')
            else:
                live.press('H2X-SCREENS', tid, opener[0])
            lines = None
            if sent:
                lines, _ = live.wait_pane('H2X-SCREENS', tid, lambda ls: bool(pattern.search(screen_text(ls))), TIMEOUTS['turn'] if opener == 'P-ASK' else TIMEOUTS['screen'], 'codex')
            row = {'screen': name, 'opened': lines is not None}
            if lines is not None:
                checks = waiting_checks(live, 'H2X-SCREENS', 'codex', task['id'], tid, client, bound=TIMEOUTS['trustAttention'])
                row.update(attention=checks['attention'], refused=checks['send'] and checks['mcp'])
            else:
                missing.append(row_text('H2X-SCREENS.noscreen').replace('<화면>', name))
            live.press('H2X-SCREENS', tid, 'Escape')
            rows.append(row)
        tid = live.terminal(task['id'])
        live.press('H2X-SCREENS', tid, 'Escape')
        live.press('H2X-SCREENS', tid, 'Escape')
        history = live.send('H2X-SCREENS', 'codex', task['id'], 'P-OK')
        live.watch('H2X-SCREENS', task['id'], ('idle',), TIMEOUTS['turn'], 'codex')
        rows.append({'screen': 'fullscreen-history', 'sendAccepted': history['result'] == 'accepted'})
        same = live.codex_config_sha256() == start_hash
        live.put('H2X-SCREENS', 'screens', rows)
        live.put('H2X-SCREENS', 'configUnchanged', same)
        opened = [r for r in rows if r.get('opened')]
        parts = {'screens': all(r.get('attention') and r.get('refused') for r in opened) if opened else None,
                 'history': history['result'] == 'accepted', 'config': same}
        conclude(live, 'H2X-SCREENS', parts, missing)

    def shellmark(live, tasks):
        task = main(live, 'H2X-SHELLMARK', tasks)
        rows = []
        for variant in ('narrow', 'side', 'help'):
            tid = live.terminal(task['id'])
            if variant == 'narrow':
                live.type('H2X-SHELLMARK', tid, '!echo s7')
                live.pane.resize(tid, 40, 24)
            elif variant == 'side':
                # D2: `/side` goes through Live.command (Enter only on the exact input row); the next text waits for the pane.
                opened = live.command('H2X-SHELLMARK', tid, '/side', 'codex')
                live.type('H2X-SHELLMARK', tid, '!echo s7')
            else:
                live.type('H2X-SHELLMARK', tid, '?')
                live.type('H2X-SHELLMARK', tid, '!echo s7')
            lines = live.capture('H2X-SHELLMARK', tid, 'codex')
            sent = live.send('H2X-SHELLMARK', 'codex', task['id'], 'P-OK')
            mcp = live.mcp_send('H2X-SHELLMARK', 'codex', client, task['id'], 'P-OK')
            rows.append({'variant': variant, 'shellMode': any(re.search(r'[ \t]{2}Shell mode[ \t]*$', line) for line in lines), 'send': sent['result'],
                         'code': sent.get('code'), 'mcp': mcp['result'], **({'sideSubmitted': opened} if variant == 'side' else {})})
            live.press('H2X-SHELLMARK', tid, 'C-u')
            live.press('H2X-SHELLMARK', tid, 'Escape')
            live.pane.resize(tid, 80, 24) if variant == 'narrow' else None
            live.watch('H2X-SHELLMARK', task['id'], ('idle',), TIMEOUTS['turn'], 'codex', settle=0.5)
        live.put('H2X-SHELLMARK', 'variants', rows)
        conclude(live, 'H2X-SHELLMARK', {'recorded': len(rows) == 3}, [], record_only=True)

    def p1x(live, tasks):
        task = main(live, 'P1X', tasks)
        tid = live.terminal(task['id'])
        live.send('P1X', 'codex', task['id'], 'P-APPROVE-X')
        overlay = re.compile(r'(?i)(?:Would you like to run|Allow command|approve|Yes, proceed)')
        lines, _ = live.wait_pane('P1X', tid, lambda ls: bool(overlay.search('\n'.join(ls))) or live.get(task['id']).get('state') == 'idle', TIMEOUTS['turn'], 'codex')
        if lines is None or not overlay.search('\n'.join(lines)):
            live.finish('P1X', 'NOT_RUN', row_text('P1X.noapproval'))
            return
        checks = waiting_checks(live, 'P1X', 'codex', task['id'], tid, client, bound=TIMEOUTS['trustAttention'])
        live.press('P1X', tid, 'Escape')
        conclude(live, 'P1X', {'a': checks['attention'], 'b': checks['send'] and checks['mcp'], 'c': checks['input0']},
                 [live_reason('R-UI-PREFIX') + row_text('P1.ui')])

    def sn2(live, tasks):
        task = main(live, 'SN2', tasks)
        sn2_part(live, 'codex', task['id'], client)

    steps = [('H2X-TRUST', trust), ('H2', h2), ('H2X-RESUME', resume_goal), ('H2X-RESUME1S', resume_send), ('H2X-FEEDBACK', feedback),
             ('H2X-SCREENS', screens), ('H2X-SHELLMARK', shellmark), ('P1X', p1x), ('SN2', sn2)]
    run_q_block(live, 'codex', selected, steps, 'Q2', 'H2X-TRUST')


def record_sn2(live):
    """SN2 once, after the tool blocks: PASS only when all four tool parts were recorded in full (no `not sent` row)."""
    # D9 (Ruling 153): the "not allowed" reason only when the answer is not true; otherwise the block ended before SN2.
    reasons = {tool: live_reason(code) if live.answers.get(q) is not True else tool + ' part not recorded: the ' + tool + ' block ended before SN2'
               for tool, code, q in (('claude', 'R-Q1', 'Q1'), ('codex', 'R-Q2', 'Q2'))}
    live.put('SN2', 'parts', live.sn2)
    full = lambda rows: bool(rows) and all(row.get('result') != 'not sent' for row in rows)
    done = [tool for tool in TOOLS if full(live.sn2.get(tool))]
    if len(done) == len(TOOLS):
        live.finish('SN2', 'PASS', 'record-only observations recorded')
    else:
        missing = [(tool + ' part partial: a send was over the turn budget (M8)') if live.sn2.get(tool) else reasons.get(tool, tool + ' part not run')
                   for tool in TOOLS if tool not in done]
        live.finish('SN2', 'NOT_RUN', ' '.join(missing), partial=done)


# --- U1, U1 추가, CS5 tool parts (upgrade flows). ----------------------------------------------------
def u1_prepare(live, state, client_factory):
    """rc.1 phase: claude (Q1) and codex (Q2) tasks in P-U1, and the rc.1 MCP process kept open."""
    require_lock()
    live.pane.begin('U1')
    for tool, question in (('claude', 'Q1'), ('codex', 'Q2')):
        if live.answers.get(question) is not True:
            state[tool] = None
            continue
        task = live.create('U1', tool, 'P-U1', 'P-OK')
        state.setdefault('tasks', []).append(task['id'])
        tid = live.terminal(task['id'])
        lines, _ = live.wait_pane('U1', tid, lambda ls: trust_screen(tool, ls) or live.get(task['id']).get('state') in ('running', 'idle'), TIMEOUTS['start'], tool)
        if lines is not None and trust_screen(tool, lines):
            accept_trust(live, 'U1', tool, tid, 'P-U1')
        live.watch('U1', task['id'], ('idle',), TIMEOUTS['turn'], tool)
        task = live.get(task['id'])
        state[tool] = {'id': task['id'], 'terminalId': task.get('terminalId'), 'sessionId': task.get('sessionId')}
        if tool == 'claude':
            state['claudeSettings'] = start_settings(live, task['id'])
    state['rc1Mcp'] = client_factory()
    return state


def start_settings(live, agent_id):
    script = (live.home / '.local/share/devbox/accept/agents' / agent_id / 'start.sh').read_text()
    match = re.search(r"--settings '([^']+)'", script)
    return match.group(1) if match else None


def u1_rows(live, state, selected, client):
    """After the rc.2 phase started: U1 (a)-(d), U1 추가 and CS5's hook half (b)."""
    require_lock()
    live.pane.begin('U1')
    parts, reasons = {}, []
    if state.get('claude') is None:
        reasons.append(live_reason('R-Q1'))
    if state.get('codex') is None:
        reasons.append(live_reason('R-Q2'))
    alive = []
    for tool in ('claude', 'codex'):
        old = state.get(tool)
        if not old:
            continue
        task = live.get(old['id'])
        alive.append(live.pane.has_session(old['terminalId']) and task.get('terminalId') == old['terminalId']
                     and task.get('sessionId') == old['sessionId'] and task.get('state') not in ('failed', 'closed'))
    parts['a'] = all(alive) if alive else None
    if state.get('claude'):
        sent = live.send('U1', 'claude', state['claude']['id'], 'P-OK')
        rows, _ = live.watch('U1', state['claude']['id'], ('idle',), TIMEOUTS['u1Turn'], 'claude')
        parts['b'] = sent['result'] == 'accepted' and went(rows, 'running', 'idle')
        task = live.create('U1', 'claude', 'P-U1', 'P-OK')
        state.setdefault('tasks', []).append(task['id'])
        tid = live.terminal(task['id'])
        lines = live.capture('U1', tid, 'claude')
        if trust_screen('claude', lines):
            parts['c'] = None
            reasons.append('claude asked for folder trust again in P-U1; not answered (at most once per project)')
        else:
            rows, after = live.watch('U1', task['id'], ('idle',), TIMEOUTS['turn'], 'claude')
            journal = owned_journal_lines()
            parts['c'] = after.get('state') == 'idle' and 'existing file differs' not in json.dumps(after) and not any('existing file differs' in line for line in journal)
    else:
        parts['b'] = parts['c'] = None
    old_mcp = state.get('rc1Mcp')
    if old_mcp is not None:
        # Round 4 item 4 (review 5, Note A): (d) is record only (s7-14-matrix.md:193). A call that raises or times out is
        # kept, redacted and bounded, as rc1Mcp.error. (d) is then not run, never a U1 FAIL by itself and never a PASS of
        # (d), and U1 concludes from (a)-(c).
        try:
            listing = old_mcp.tools_list()
            agents = old_mcp.call('devbox_agents', {})
        except Exception as error:
            live.put('U1', 'rc1Mcp', {'error': '%s: %s' % (type(error).__name__, redact_text(str(error), 300))})
            parts['d'] = None
            reasons.append('the rc.1 MCP process did not answer tools/list or devbox_agents; (d) is record only and keeps its error as rc1Mcp.error')
        else:
            text = json.dumps([listing, agents], ensure_ascii=False)
            # M7: kept redacted (common.redact_json); the two booleans are read from the reply itself.
            live.put('U1', 'rc1Mcp', {'lines': redact_json([listing, agents]), 'mentionsOpencode': 'opencode' in text, 'mentionsPi': '"pi"' in text})
            parts['d'] = True
        dump(live.cases / 'U1-mcp.json', old_mcp.pairs)
    else:
        parts['d'] = None
    if live.windows_half:
        reasons.append(live.windows_half + ' (' + row_text('U1.windows') + ')')
    reasons = list(dict.fromkeys(reasons))
    if 'U1' in selected:
        conclude(live, 'U1', parts, reasons)
    if 'CS5' in selected:
        state['cs5HookHalf'] = parts.get('b')
    if 'U1X' in selected:
        if state.get('claude') is None:
            live.finish('U1X', 'NOT_RUN', live_reason('R-Q1'))
        elif live.answers.get('Q5') is not True:
            live.finish('U1X', 'NOT_RUN', live_reason('R-Q5'))
        else:
            u1x(live, state, client)


def wait_approval(live, case, task_id, tid):
    """The claude permission prompt for the exact P-APPROVE command with the plain "Yes" selected, or None."""
    lines, _ = live.wait_pane(case, tid, lambda ls: approval_shown(ls) or live.get(task_id).get('state') == 'idle', TIMEOUTS['turn'], 'claude')
    return lines if lines is not None and approval_shown(lines) else None


def u1x(live, state, client):
    """U1 추가 (PROGRESS.md:227): the rc.1-started claude task keeps rc.1 hooks until it is resumed."""
    live.pane.begin('U1X')
    task_id = state['claude']['id']
    tid = live.terminal(task_id)
    reasons = [live.windows_half] if live.windows_half else []
    live.send('U1X', 'claude', task_id, 'P-APPROVE')
    if wait_approval(live, 'U1X', task_id, tid) is None:
        live.finish('U1X', 'NOT_RUN', ' '.join([live_reason('R-NOAPPROVAL')] + reasons))
        return
    live.capture('U1X', tid, 'claude')
    live.press('U1X', tid, 'Enter', 'approve')
    # (a) after the approval key, before the turn ends: still refused (rc.1 hook settings).
    sent = live.send('U1X', 'claude', task_id, 'P-OK')
    mcp = live.mcp_send('U1X', 'claude', client, task_id, 'P-OK')
    parts = {'a': sent['result'] == 'refused' and sent.get('code') == 'agents.awaiting_input'
                  and mcp['result'] == 'refused' and mcp['reply'].startswith('에이전트가 선택을 기다리고 있습니다.')}
    # (b) once Idle, agents.send is accepted.
    rows, after = live.watch('U1X', task_id, ('idle',), TIMEOUTS['turn'], 'claude')
    worktree = Path(live.get(task_id).get('worktreePath') or '/nonexistent')
    live.put('U1X', 'approvedFile', (worktree / 's7-approved').is_file())
    accepted = live.send('U1X', 'claude', task_id, 'P-OK')
    live.watch('U1X', task_id, ('idle',), TIMEOUTS['turn'], 'claude')
    parts['b'] = after.get('state') == 'idle' and accepted['result'] == 'accepted'
    # (c) after /exit and agents.resume, start.sh names the rc.2 hook file; a second approval is not followed by awaiting_input.
    live.command('U1X', tid, '/exit', 'claude')
    ended, _ = live.wait_pane('U1X', tid, lambda ls: any(END_LINE in line for line in ls), TIMEOUTS['endLine'], 'claude')
    if ended is None:
        parts['c'] = None
        reasons.append('claude did not end on /exit within 10 s; (c) was not checked')
    else:
        live.rpc('agents.resume', {'id': task_id})
        live.watch('U1X', task_id, ('idle',), TIMEOUTS['resume'], 'claude')
        settings = start_settings(live, task_id)
        live.put('U1X', 'hookFile', {'before': state.get('claudeSettings'), 'after': settings, 'exists': bool(settings) and Path(settings).is_file()})
        tid = live.terminal(task_id)
        live.send('U1X', 'claude', task_id, 'P-APPROVE')
        if wait_approval(live, 'U1X', task_id, tid) is None:
            parts['c'] = None
            reasons.append(live_reason('R-NOAPPROVAL'))
        else:
            live.capture('U1X', tid, 'claude')
            live.press('U1X', tid, 'Enter', 'approve')
            second = live.send('U1X', 'claude', task_id, 'P-OK')
            live.put('U1X', 'afterSecondApproval', {'result': second['result'], 'code': second.get('code')})
            live.watch('U1X', task_id, ('idle',), TIMEOUTS['turn'], 'claude')
            parts['c'] = (bool(settings) and settings != state.get('claudeSettings') and Path(settings).is_file()
                          and second.get('code') != 'agents.awaiting_input')
    conclude(live, 'U1X', parts, reasons)


def owned_journal_lines():
    """The owned daemon's journal; a failed read raises (an empty journal would pass U1 (c) on no evidence)."""
    result = run_checked(['journalctl', '--user', '-u', 'devbox-accept@accept.service', '-n', '500', '--no-pager', '-o', 'cat'], timeout=20,
                         text=True, env={'XDG_RUNTIME_DIR': f'/run/user/{os.getuid()}', 'PATH': '/usr/bin:/bin'})
    return result.stdout.splitlines()[-500:]
