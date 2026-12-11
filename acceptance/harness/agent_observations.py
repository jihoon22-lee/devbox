"""Shared row decisions and observation helpers for the real tool cases."""
from agent_inputs import (
    BLOCK_CAPS, BudgetExceeded, END_LINE, EXIT_COMMANDS, POLL, Refused, StopPrompt, TIMEOUTS,
    TIMEOUT_TEXT, TOOLS, stop_evidence,
)
from agent_pane import tokens_total
from common import error_evidence, require_lock


def idle_follow(rows):
    """Seconds from the first capture of the final pane content (with a reply) to Idle in agents.list."""
    idle = next((r for r in rows if r['list'] == 'idle'), None)
    if idle is None:
        return None
    final = rows[-1]['pane']
    first = next((r for r in rows if r['pane'] == final and r['ok']), None)
    return None if first is None else round(idle['t'] - first['t'], 3)


def went(rows, *states):
    seen = [r['get'] for r in rows]
    index = 0
    for state in seen:
        if index < len(states) and state == states[index]:
            index += 1
    return index == len(states)


def h_checks(live, case, tool, task, rows):
    """H1-H4 (a)-(d) for a task whose launch was watched. Returns {part: True|False|None(not run)}."""
    parts = {}
    delay = idle_follow(rows)
    live.put(case, 'idleFollowSeconds', delay)
    parts['a'] = went(rows, 'running', 'idle') and delay is not None and delay <= 2.0
    session = live.get(task['id']).get('sessionId')
    tid = live.terminal(task['id'])
    if not live.command(case, tid, EXIT_COMMANDS[tool], tool):
        parts['b'] = None
        live.put(case, 'resume', EXIT_COMMANDS[tool] + ' stayed in the composer')
    else:
        ended, waited = live.wait_pane(case, tid, lambda lines: any(END_LINE in line for line in lines), TIMEOUTS['endLine'], tool)
        live.put(case, 'endLineSeconds', waited)
        if ended is None:
            parts['b'] = None
            live.put(case, 'resume', 'end line did not appear within 10 s')
        else:
            resumed = live.rpc('agents.resume', {'id': task['id']})
            rows2, after = live.watch(case, task['id'], ('idle',), TIMEOUTS['resume'], tool)
            live.put(case, 'resume', {'sessionBefore': session, 'sessionAfter': resumed.get('sessionId'), 'state': after.get('state')})
            parts['b'] = resumed.get('sessionId') == session and after.get('state') == 'idle'
    usage = live.rpc('agents.usage', {'id': task['id']})
    item = live.listed(task['id']) or {}
    total, listed = tokens_total(usage.get('tokens')), tokens_total(item.get('tokens'))
    live.put(case, 'usage', {'usageTotal': total, 'listTotal': listed, 'truncated': usage.get('truncated')})
    parts['c'] = bool(total) and total > 0 and total == listed
    doctor = live.doctor_rows()
    live.put(case, 'doctor', doctor)
    parts['d'] = all(doctor.get('tool.' + t, {}).get('status') == 'ok' for t in TOOLS)
    bad = {k: v for k, v in doctor.items() if k in ['tool.' + t for t in TOOLS] and v.get('status') != 'ok'}
    if bad and len(bad) == len([k for k in bad if TIMEOUT_TEXT.search(bad[k].get('message', ''))]):
        # Changes §1.6: a tool.* row that reports the 2 s probe deadline is a shell-init stall candidate.
        first = sorted(bad)[0]
        live.put(case, 'failure', {'step': 'doctor:' + first, 'reason': 'system.doctor %s: %s' % (first, bad[first]['message']),
                                   'shellInit': 'doctor-tool', 'message': bad[first]['message'], 'timeout': True})
    return parts


def conclude(live, case, parts, not_run_reasons, record_only=False):
    """PASS only when every part ran and passed; FAIL if a part that ran failed; else NOT_RUN(부분: …)."""
    failed = [k for k, v in parts.items() if v is False]
    passed = [k for k, v in parts.items() if v is True]
    live.put(case, 'parts', parts)
    stall = live.data.get(case, {}).pop('failure', None)
    if failed:
        # Only a doctor-row stall that is the sole failing part is offered to the interop attribution.
        failure = stall if failed == ['d'] and stall else {'step': case, 'reason': 'parts ' + ','.join(failed)}
        live.finish(case, 'FAIL', 'Failed parts: ' + ', '.join(failed), failure=failure)
    elif not not_run_reasons and len(passed) == len(parts):
        live.finish(case, 'PASS', 'record-only observations recorded' if record_only else None)
    else:
        live.finish(case, 'NOT_RUN', ' '.join(not_run_reasons) or 'Parts not run: ' + ', '.join(k for k, v in parts.items() if v is None), partial=passed)


def waiting_checks(live, case, tool, agent_id, tid, client, text='P-OK', bound=None, since=None):
    """Attention waiting within the bound, agents.send and MCP refused with awaiting_input, pane input 0.

    Ruling 85: the bound is the caller's. A hook-detected wait keeps TIMEOUTS['attention'] (2 s) from this call; the
    folder-trust rows pass TIMEOUTS['trustAttention'] (7.0 s, Ruling 86) and `since`, the time of the first capture that
    showed the trust screen. codex's output-detected waits whose parts count `attention` (H2X-RESUME (b), H2X-SCREENS,
    P1X (a)) pass the same bound, from this call (R3-M2). The `checks` dict, every key and value, goes to the case as
    `checks` on every exit, and the bound as `attentionBoundSeconds` (round 2 item 3).

    Fix round 1 I1: the product's own detector is what these rows test, so the harness never relies on it alone.
    Nothing is sent unless `waiting` was observed; and right before each of the two sends a fresh agents.get must
    still say `waiting` and a fresh capture must show no stop screen. Otherwise that send and every later one are
    skipped and (b) is false; a stop screen records (b) false and ends the row (R-PROMPT). The gate rows are kept
    as `sendGate`. M11: a screen can still appear between that capture and the send; the re-check narrows it."""
    bound = TIMEOUTS['attention'] if bound is None else bound
    start = live.clock.monotonic() if since is None else since
    attention, state = None, None
    while live.clock.monotonic() - start <= max(TIMEOUTS['attentionBound'], bound):
        state = live.get(agent_id).get('state')
        if state == 'waiting':
            attention = round(live.clock.monotonic() - start, 3)
            break
        live.clock.sleep(POLL)
    live.put(case, 'attentionSeconds', attention)
    live.put(case, 'attentionBoundSeconds', bound)
    checks = {'attention': attention is not None and attention <= bound, 'send': False, 'mcp': False, 'mcpRefused': False,
              'input0': False}
    live.note(case, 'checks', checks)  # the same dict: what the returns below set is what the evidence keeps
    gates = []
    live.put(case, 'sendGate', gates)
    if attention is None:
        gates.append({'before': 'agents.send', 'state': state, 'sent': False, 'why': 'waiting was never observed'})
        return checks

    def gate(path):
        state = live.get(agent_id).get('state')
        try:
            lines = live.capture(case, tid, tool)
        except StopPrompt as error:
            gates.append({'before': path, 'state': state, 'sent': False, 'stop': error.pattern})
            live.put(case, 'parts', {'b': False})
            raise
        gates.append({'before': path, 'state': state, 'sent': state == 'waiting'})
        return state == 'waiting', lines
    buffers = live.pane.list_buffers()
    ok, before = gate('agents.send')
    if not ok:
        return checks
    sent = live.send(case, tool, agent_id, text)
    checks['send'] = sent['result'] == 'refused' and sent.get('code') == 'agents.awaiting_input'
    ok, _ = gate('mcp')
    if not ok:
        return checks
    mcp = live.mcp_send(case, tool, client, agent_id, text)
    after = live.capture(case, tid, tool)
    new_buffers = [b for b in live.pane.list_buffers() if b not in buffers]
    checks.update(mcp=mcp['result'] == 'refused' and mcp['reply'].startswith('에이전트가 선택을 기다리고 있습니다.'), mcpRefused=mcp['result'] == 'refused',
                  input0=before == after and not new_buffers)
    return checks


def sn2_part(live, tool, agent_id, client):
    """SN2, record only: per path and character, the result, how the pane shows it and the reply.

    M8: a send the tool's one turn cap refuses is not made. It is kept as `not sent` (code `turn-budget`) and the part
    stays partial in record_sn2(); the sends before it are kept. pi needs six turns here (create, K1X-SEND and these
    four) against pi 5, so its last MCP send is the one refused."""
    rows = []
    tid = live.terminal(agent_id)
    for path in ('agents.send', 'mcp'):
        for key in ('T-ZW1', 'T-ZW2'):
            try:
                row = live.send('SN2', tool, agent_id, key) if path == 'agents.send' else live.mcp_send('SN2', tool, client, agent_id, key)
            except BudgetExceeded as error:
                rows.append({'tool': tool, 'path': path, 'text': key, 'result': 'not sent', 'code': 'turn-budget', 'reason': str(error)[:200]})
                continue
            settled, _ = live.watch('SN2', agent_id, ('idle',), TIMEOUTS['turn'], tool)
            lines = live.capture('SN2', tid, tool)
            rows.append({'tool': tool, 'path': path, 'text': key, 'result': row['result'], 'code': row.get('code'),
                         'shellOutput': any(line.strip() == 'devbox-ok' for line in lines),
                         'asPrompt': any('!echo devbox-ok' in line for line in lines), 'stateAfter': settled[-1]['get'] if settled else None})
    live.sn2[tool] = rows


def run_block(live, tool, selected, steps):
    """Run a tool block's rows in order. A guard refusal, a stop screen or an error ends the block safely.

    SN2 is concluded once by record_sn2(); a block that ends early leaves its SN2 part unrecorded,
    unless the SN2 step itself raised (then SN2 is FAIL, which sticks).
    """
    if not selected:
        return
    require_lock()
    live.pane.stopped = None
    deadline = live.clock.monotonic() + BLOCK_CAPS[tool]
    pending = [case for case, _ in steps if case in selected]
    tasks = []
    current = None
    try:
        for case, step in steps:
            if case not in selected:
                continue
            if live.clock.monotonic() > deadline:
                raise Refused('Block time cap reached for ' + tool)
            current = case
            live.pane.begin(case)
            step(live, tasks)
            pending.remove(case)
            current = None
    except StopPrompt as error:
        if current is not None:
            # Fix round 1 item 7 and round 2 item 1: the pattern, the matched lines with their context and the last 15
            # captured lines (redacted, bounded), on the case whose capture stopped.
            live.put(current, 'stop', stop_evidence(error))
        reason = live_reason('R-PROMPT') + ' (' + str(error)[:120] + ')'
        for case in [c for c in pending if c != 'SN2']:
            live.finish(case, 'NOT_RUN', reason)
    except Refused as error:
        for case in [c for c in pending if c != 'SN2']:
            live.finish(case, 'NOT_RUN', 'Harness guard refused: ' + str(error)[:300])
    except Exception as error:
        for case in pending:
            if case == current:
                live.put(case, 'error', error_evidence(error))
                live.finish(case, 'FAIL', 'Row failed: %s: %s' % (type(error).__name__, str(error)[:500]),
                            failure={'step': case, 'reason': str(error)[:500], 'stderr': getattr(error, 'stderr', None)})
            elif case != 'SN2':
                live.finish(case, 'NOT_RUN', 'Not reached: an earlier row of the %s block failed' % tool)
    finally:
        for agent_id in tasks:
            live.end('cleanup-' + tool, agent_id)
        live.put('cleanup-' + tool, 'pane', live.pane.restore())


def live_reason(code):
    import evidence
    return evidence.reason(code)


def row_text(key):
    import evidence
    return evidence.ROW_TEXT[key]
