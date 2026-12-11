"""Owned tool trust and approval rows for Claude and Codex."""
from agent_inputs import (
    CLAUDE_TRUST_SELECTED, CLAUDE_TRUST_TEXT, CODEX_TRUST_SCREEN, ENDED_STATES, END_CODE, END_LINE,
    EXIT_REASON, POLL, Refused, STOP_LINES, TIMEOUTS, approval_shown, bounded,
)
from agent_observations import conclude, h_checks, live_reason, row_text, run_block, sn2_part, waiting_checks, went
from agent_pane import digest_lines
from pathlib import Path


# --- claude: H1 추가(신뢰 대화), then with Q1 H1, 셸 모드, ? 도움말, P1, SN2 claude part. ------------------
def trust_screen(tool, lines):
    text = '\n'.join(lines)
    if tool == 'claude':
        return all(s in text for s in CLAUDE_TRUST_TEXT)
    return 'Folder access' in text and bool(CODEX_TRUST_SCREEN.search(text))


def screen_text(lines):
    """The screen without codex composer lines (D8): a typed `/feedback` or `/goal ...` must not satisfy its own screen predicate."""
    return '\n'.join(line for line in lines if not line.lstrip().startswith('›'))


def accept_trust(live, case, tool, tid, project):
    """Rule (ii): with the answer yes, move to the trust option, re-capture, then Enter once per project."""
    if tool == 'claude':
        lines = live.capture(case, tid, tool)
        if not CLAUDE_TRUST_SELECTED.search('\n'.join(lines)):
            live.press(case, tid, 'Down')
            deadline = live.clock.monotonic() + TIMEOUTS['trustSelect']
            while True:
                lines = live.capture(case, tid, tool)
                if CLAUDE_TRUST_SELECTED.search('\n'.join(lines)):
                    break
                if live.clock.monotonic() >= deadline:
                    raise Refused('claude trust option not selected within 3 s after Down')
                live.clock.sleep(POLL)
        live.press(case, tid, 'Enter', 'trust-claude', project)
    else:
        live.capture(case, tid, tool)
        live.press(case, tid, 'Enter', 'trust-codex', project)


UNREAD = object()  # trust_row's config_before when the caller did not read the codex hash


def end_code(lines, task=None):
    """The code of the product's end line (crates/agents/src/start.rs:132), else the task's `exit:N` reason
    (state.rs:86), else None."""
    for line in reversed(lines or []):
        match = END_CODE.search(line) if END_LINE in line else None
        if match:
            return int(match.group(1))
    reason = EXIT_REASON.fullmatch(str((task or {}).get('reason') or ''))
    return int(reason.group(1)) if reason else None


def trust_row(live, case, tool, task, client, state, config_before=UNREAD):
    """H1 추가(신뢰 대화) / H2 추가: observe the first task's folder-trust screen; no key on it.

    Round 2 item 3 (Ruling 85): (b)'s attention bound is TIMEOUTS['trustAttention'], from the first capture that showed
    the trust screen. Item 4: the product's end line on the pane, or an ended task (failed, review or closed, or
    toolExited), before any trust screen ends the row NOT_RUN with the toolExit sentence; its code and the redacted
    last STOP_LINES lines are kept as `toolExit`. N2: the codex hash is read by the caller before agents.create
    (`config_before`); the claude flag and the codex hash are recorded on every path."""
    if tool == 'codex' and config_before is UNREAD:
        config_before = live.codex_config_sha256()
    row = 'H1X-TRUST' if tool == 'claude' else 'H2X-TRUST'
    tid = live.terminal(task['id'])
    seen = {}

    def shown(lines):
        if trust_screen(tool, lines):
            seen['screen'] = live.clock.monotonic()  # the first capture that showed it; no agents.get in between
            return True
        if any(END_LINE in line for line in lines):
            seen['ended'] = None
            return True
        current = live.get(task['id'])
        if current.get('state') in ENDED_STATES or current.get('toolExited'):
            seen['ended'] = current
            return True
        return False

    def trust_files():
        """The claude flag (hasTrustDialogAccepted for the project or the task folder) or the codex hash; True when
        neither changed what this row tests."""
        if tool == 'claude':
            project = live.load()['projectPaths']['P-TOOLS']
            worktree = live.get(task['id']).get('worktreePath')
            trusted = {'project': live.claude_trusted(project), 'worktree': live.claude_trusted(worktree)}
            live.put(case, 'trustEntryPresent', {k: v is not None for k, v in trusted.items()})
            live.put(case, 'trustFlagSet', any(trusted.values()))
            return not any(trusted.values())
        after = live.codex_config_sha256()
        live.put(case, 'configSha256', {'before': config_before, 'after': after, 'unchanged': after == config_before})
        return after == config_before

    lines, seconds = live.wait_pane(case, tid, shown, TIMEOUTS['screen'], tool)
    live.put(case, 'trustScreen', {'seen': 'screen' in seen, 'seconds': seconds if 'screen' in seen else None})
    if 'ended' in seen:
        ended = seen['ended']
        code = end_code(lines, ended)
        if code is None and ended is None:
            ended = live.get(task['id'])
            code = end_code([], ended)
        kept = list(lines)
        while kept and not kept[-1].strip():
            kept.pop()  # the pane below the last output is blank; the last lines are the tool's
        exit_row = {'code': code, 'lastLines': bounded(kept[-STOP_LINES:])}
        if ended is not None:
            exit_row['task'] = {k: ended.get(k) for k in ('state', 'reason', 'toolExited')}
        live.put(case, 'toolExit', exit_row)
        trust_files()
        live.finish(case, 'NOT_RUN', row_text(row + '.toolExit').format(code='?' if code is None else code))
        return False
    if lines is None:
        trust_files()
        live.finish(case, 'NOT_RUN', row_text(row + '.absent'))
        return False
    checks = waiting_checks(live, case, tool, task['id'], tid, client, bound=TIMEOUTS['trustAttention'], since=seen['screen'])
    parts = {'b': all(checks.values())}
    unchanged = trust_files()
    if tool == 'claude':
        parts['b'] = parts['b'] and unchanged
        fixture_lines = ['Accessing workspace:', 'Yes, I trust this folder', 'No, exit', 'Enter to confirm']
        live.put(case, 'layout', {line: any(line in s for s in lines) for line in fixture_lines})
    else:
        which = [name for name in ('Trust and continue', 'Open restricted', 'Open existing task') if name in '\n'.join(lines)]
        live.put(case, 'screen', which)
        parts['c'] = unchanged
    parts['a'] = True
    state['trustScreen'] = True
    conclude(live, case, parts, [])
    return True


def claude_block(live, selected, client):
    state = {}

    def trust(live, tasks):
        task = live.create('H1X-TRUST', 'claude', 'P-TOOLS', 'P-OK')
        tasks.append(task['id'])
        state['task'] = task
        trust_row(live, 'H1X-TRUST', 'claude', task, client, state)

    def main(live, case, tasks):
        if 'task' not in state:  # H1 추가(신뢰 대화) was not selected: the first claude task starts here
            state['task'] = live.create(case, 'claude', 'P-TOOLS', 'P-OK')
            tasks.append(state['task']['id'])
        if 'launch' not in state:
            if live.answers.get('Q1') is not True:
                raise Refused(live_reason('R-Q1'))
            tid = live.terminal(state['task']['id'])
            lines = live.capture(case, tid, 'claude')
            if trust_screen('claude', lines):
                accept_trust(live, case, 'claude', tid, 'P-TOOLS')
            state['launch'], _ = live.watch(case, state['task']['id'], ('idle',), TIMEOUTS['turn'], 'claude')
        return state['task']

    def h1(live, tasks):
        task = main(live, 'H1', tasks)
        conclude(live, 'H1', h_checks(live, 'H1', 'claude', task, state['launch']), [live_reason('R-TOAST')])

    def shell(live, tasks):
        task = main(live, 'H1X-SHELL', tasks)
        tid = live.terminal(task['id'])
        live.type('H1X-SHELL', tid, '! echo ok')
        lines = live.capture('H1X-SHELL', tid, 'claude')
        footer = any('! for shell mode' in line for line in lines[-6:])
        checks = waiting_checks(live, 'H1X-SHELL', 'claude', task['id'], tid, client)
        draft = live.capture('H1X-SHELL', tid, 'claude')
        live.put('H1X-SHELL', 'layout', {'shellModeFooterInLast6': footer, 'draftKept': any('echo ok' in line for line in draft[-6:])})
        live.press('H1X-SHELL', tid, 'C-u')
        cleared = live.capture('H1X-SHELL', tid, 'claude')
        parts = {'a': footer, 'b': checks['send'] and checks['mcp'] and checks['input0'], 'c': True,
                 'd': not any('echo ok' in line for line in cleared[-6:])}
        conclude(live, 'H1X-SHELL', parts, [])

    def help_row(live, tasks):
        task = main(live, 'H1X-HELP', tasks)
        tid = live.terminal(task['id'])
        live.type('H1X-HELP', tid, '?')
        lines = live.capture('H1X-HELP', tid, 'claude')
        sent = live.send('H1X-HELP', 'claude', task['id'], 'P-OK')
        mcp = live.mcp_send('H1X-HELP', 'claude', client, task['id'], 'P-OK')
        live.press('H1X-HELP', tid, 'Escape')
        live.watch('H1X-HELP', task['id'], ('idle',), TIMEOUTS['turn'], 'claude')
        live.put('H1X-HELP', 'record', {'footerInLast6': any('! for shell mode' in line for line in lines[-6:]), 'send': sent['result'],
                                        'sendCode': sent.get('code'), 'mcp': mcp['result']})
        conclude(live, 'H1X-HELP', {'recorded': True}, [], record_only=True)

    def p1(live, tasks):
        task = main(live, 'P1', tasks)
        conclude(live, 'P1', *approval_row(live, 'P1', task, client), )

    def sn2(live, tasks):
        task = main(live, 'SN2', tasks)
        sn2_part(live, 'claude', task['id'], client)

    def gated(step):
        def run(live, tasks):
            if live.answers.get('Q1') is not True:
                raise Refused(live_reason('R-Q1'))
            step(live, tasks)
        return run

    steps = [('H1X-TRUST', trust), ('H1', gated(h1)), ('H1X-SHELL', gated(shell)), ('H1X-HELP', gated(help_row)), ('P1', gated(p1)),
             ('SN2', gated(sn2))]
    run_q_block(live, 'claude', selected, steps, 'Q1', 'H1X-TRUST')


def run_q_block(live, tool, selected, steps, question, trust_case):
    """The trust row always runs; the answer-gated rows end NOT_RUN with R-Q1/R-Q2 when the answer is no."""
    if live.answers.get(question) is not True:
        gated = [case for case, _ in steps if case != trust_case and case in selected and case != 'SN2']
        for case in gated:
            live.finish(case, 'NOT_RUN', live_reason('R-' + question))
        if 'SN2' in selected:
            live.sn2[tool] = None
        run_block(live, tool, {trust_case} & set(selected), steps[:1])
        return
    run_block(live, tool, selected, steps)


def approval_row(live, case, task, client):
    """P1 / U1 추가 (a)-(e): the claude permission prompt for the exact P-APPROVE command (changes §8.1.2 iii)."""
    tid = live.terminal(task['id'])
    sent = live.send(case, 'claude', task['id'], 'P-APPROVE')
    lines, seconds = live.wait_pane(case, tid, lambda ls: approval_shown(ls) or live.get(task['id']).get('state') == 'idle', TIMEOUTS['turn'], 'claude')
    if lines is None or not approval_shown(lines):
        return {'prompt': None}, [live_reason('R-NOAPPROVAL')]
    checks = waiting_checks(live, case, 'claude', task['id'], tid, client)
    parts = {'a': checks['attention'], 'b': checks['send'] and checks['mcp'], 'c': checks['input0']}
    reasons = []
    if case == 'P1':
        reasons.append(live_reason('R-UI-PREFIX') + row_text('P1.ui'))
    if live.answers.get('Q5') is not True:
        live.press(case, tid, 'Escape')
        parts.update(d=None, e=None)
        reasons.append(live_reason('R-Q5'))
        return parts, reasons
    if case == 'P1':
        # (d) the product-style send (tmux.rs:419-422) on the dialog, once; rule (iii) still has to hold.
        live.pane.paste(tid, 's7-paste-probe')
        live.note(case, 'keys', {'t': round(live.clock.monotonic(), 3), 'paste': 's7-paste-probe'})
        pasted = live.capture(case, tid, 'claude')
        try:
            live.press(case, tid, 'Enter', 'approve')
        except Refused:
            live.put(case, 'pasteEnter', {'enterSent': False, 'dialogAfterPaste': digest_lines(pasted)})
            live.press(case, tid, 'Escape')
            parts.update(d=None, e=None)
            reasons.append('After the paste the dialog no longer showed the plain once approval for the command; no Enter was sent')
            return parts, reasons
        after = live.capture(case, tid, 'claude')
        still = approval_shown(after)
        live.put(case, 'pasteEnter', {'enterSent': True, 'dialogStillOpen': still})
        if still:
            live.press(case, tid, 'Enter', 'approve')
    else:
        live.capture(case, tid, 'claude')
        live.press(case, tid, 'Enter', 'approve')
    rows, _ = live.watch(case, task['id'], ('idle',), TIMEOUTS['turn'], 'claude')
    worktree = Path(live.get(task['id']).get('worktreePath') or '/nonexistent')
    parts['d'] = True
    parts['e'] = went(rows, 'running', 'idle') and (worktree / 's7-approved').is_file()
    live.put(case, 'approvedFile', (worktree / 's7-approved').is_file())
    return parts, reasons
