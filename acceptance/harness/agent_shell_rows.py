"""The opencode and pi acceptance rows."""
import hashlib
import json
import os
import re
import shlex
import subprocess
from agent_inputs import END_LINE, TIMEOUTS, text_for
from agent_observations import (
    conclude, h_checks, idle_follow, live_reason, row_text, run_block, sn2_part, waiting_checks, went,
)
from common import agent_scope_of, redact_text, run_checked
from pathlib import Path


# --- opencode block: H3, the H3 추가 rows, SN1, SN2 opencode part. ------------------------------------
def opencode_block(live, selected, client):
    state = {}

    def h3(live, tasks):
        task = live.create('H3', 'opencode', 'P-TOOLS', 'P-OK')
        tasks.append(task['id'])
        state['task'] = task
        rows, _ = live.watch('H3', task['id'], ('idle',), TIMEOUTS['turn'], 'opencode')
        state['launch'] = rows
        parts = h_checks(live, 'H3', 'opencode', task, rows)
        state['resume'] = live.data['H3'].get('transitions', [[]])[-1]
        conclude(live, 'H3', parts, [live_reason('R-TOAST')])

    def ensure(live, tasks, case):
        if 'task' not in state:
            task = live.create(case, 'opencode', 'P-TOOLS', 'P-OK')
            tasks.append(task['id'])
            state['task'] = task
            state['launch'], _ = live.watch(case, task['id'], ('idle',), TIMEOUTS['turn'], 'opencode')
        return state['task']

    def report(live, tasks):
        ensure(live, tasks, 'H3X-REPORT')
        launch, resume = state.get('launch') or [], state.get('resume') or []
        follow = idle_follow(launch)
        quiet = [r for r in resume if r['list'] == 'idle']
        changes = [i for i in range(1, len(quiet)) if quiet[i]['list'] != quiet[i - 1]['list'] and quiet[i]['pane'] == quiet[i - 1]['pane']]
        live.put('H3X-REPORT', 'launchFollowSeconds', follow)
        parts = {'launch': went(launch, 'running', 'idle') and follow is not None and follow <= 2.0,
                 'resume': (None if not resume else (not changes and bool(quiet)))}
        conclude(live, 'H3X-REPORT', parts, [] if resume else ['The resume timeline is from H3; H3 was not run'])

    def config(live, tasks):
        task = ensure(live, tasks, 'H3X-CONFIG')
        conclude(live, 'H3X-CONFIG', *opencode_config(live, task))

    def shell(live, tasks):
        task = ensure(live, tasks, 'H3X-SHELL')
        tid = live.terminal(task['id'])
        live.type('H3X-SHELL', tid, '!')
        lines = live.capture('H3X-SHELL', tid, 'opencode')
        hint = any('esc exit shell mode' in line for line in lines)
        checks = waiting_checks(live, 'H3X-SHELL', 'opencode', task['id'], tid, client)
        live.press('H3X-SHELL', tid, 'Escape')
        live.pane.paste(tid, '!')
        live.note('H3X-SHELL', 'keys', {'t': round(live.clock.monotonic(), 3), 'paste': '!'})
        pasted = live.capture('H3X-SHELL', tid, 'opencode')
        live.put('H3X-SHELL', 'pastedBangShellMode', any('esc exit shell mode' in line for line in pasted))
        live.press('H3X-SHELL', tid, 'Escape')
        parts = {'a': hint, 'b': checks['send'] and checks['mcpRefused'] and checks['input0'], 'c': True}
        conclude(live, 'H3X-SHELL', parts, [row_text('H3X-SHELL.retry')])

    def sn1(live, tasks):
        task = ensure(live, tasks, 'SN1')
        tid = live.terminal(task['id'])
        before = live.capture('SN1', tid, 'opencode')
        results = [live.send('SN1', 'opencode', task['id'], key) for key in ('T-FF', 'T-ANSI')]
        mcp = [live.mcp_send('SN1', 'opencode', client, task['id'], key) for key in ('T-FF', 'T-ANSI')]
        after = live.capture('SN1', tid, 'opencode')
        parts = {'a': all(r['result'] == 'refused' and r.get('code') == 'agents.control_characters' for r in results),
                 'b': all(r['result'] == 'refused' and r['reply'].startswith('보낼 글에 제어 문자가 있어') for r in mcp),
                 'c': before == after}
        conclude(live, 'SN1', parts, [live_reason('R-UI-PREFIX') + row_text('SN1.ui')])

    def sn2(live, tasks):
        task = ensure(live, tasks, 'SN2')
        sn2_part(live, 'opencode', task['id'], client)

    def exits(live, tasks):
        task = ensure(live, tasks, 'H3X-EXIT')
        rows = []
        for key in ('exit', 'quit', ':q'):
            settled, _ = live.watch('H3X-EXIT', task['id'], ('idle',), TIMEOUTS['turn'], 'opencode', settle=0.2)
            sent = live.send('H3X-EXIT', 'opencode', task['id'], key)
            tid = live.terminal(task['id'])
            ended, _ = live.wait_pane('H3X-EXIT', tid, lambda lines: any(END_LINE in line for line in lines), TIMEOUTS['endLine'], 'opencode')
            row = {'text': key, 'send': sent['result'], 'code': sent.get('code'), 'exited': ended is not None}
            if ended is not None:
                before = live.get(task['id']).get('sessionId')
                resumed = live.rpc('agents.resume', {'id': task['id']})
                row['sameSession'] = resumed.get('sessionId') == before
                live.watch('H3X-EXIT', task['id'], ('idle',), TIMEOUTS['resume'], 'opencode')
            rows.append(row)
        live.put('H3X-EXIT', 'texts', rows)
        conclude(live, 'H3X-EXIT', {'recorded': len(rows) == 3}, [], record_only=True)

    def env(live, tasks):
        task = live.create('H3X-ENV', 'opencode', 'P-TOOLS', 'P-ENV')
        tasks.append(task['id'])
        live.watch('H3X-ENV', task['id'], ('idle',), TIMEOUTS['turn'], 'opencode')
        tid = live.terminal(task['id'])
        lines = live.capture('H3X-ENV', tid, 'opencode')
        names = lambda ls: {n for n in ('DEVBOX_BIN', 'DEVBOX_INSTANCE', 'DEVBOX_AGENT_ID', 'DEVBOX_AGENT_LAUNCH') if any(n + '=' in line or n + ' ' in line or line.strip() == n for line in ls)}
        tool_names = names(lines)
        # D2: Enter only after the input row is exactly the command; without that (b) was not run.
        sent = live.command('H3X-ENV', tid, "!env | grep '^DEVBOX_'", 'opencode')
        shown = None
        if sent:
            shown, _ = live.wait_pane('H3X-ENV', tid, lambda ls: 'DEVBOX_INSTANCE' in '\n'.join(ls[-30:]), TIMEOUTS['screen'], 'opencode')
        shell_names = names(shown or [])
        scope, scope_error = scope_env_names(task['id'])
        live.put('H3X-ENV', 'names', {'tool': sorted(tool_names), 'shell': sorted(shell_names), 'scope': scope, 'scopeError': scope_error})
        parts = {'a': {'DEVBOX_BIN', 'DEVBOX_INSTANCE'} <= tool_names and not tool_names & {'DEVBOX_AGENT_ID', 'DEVBOX_AGENT_LAUNCH'},
                 'b': (shown is not None and shell_names == tool_names) if sent else None, 'c': scope is not None}
        reasons = [row_text('H3X-ENV.editor')]
        if not sent:
            reasons.append('The shell command was not shown as the input row; no Enter was sent and (b) was not checked')
        conclude(live, 'H3X-ENV', parts, reasons)

    def nest(live, tasks):
        live.budget.nest('opencode')
        task = live.create('H3X-NEST', 'opencode', 'P-TOOLS', 'P-NEST')
        tasks.append(task['id'])
        before = live.get(task['id']).get('sessionId')
        rows, after = live.watch('H3X-NEST', task['id'], ('idle', 'failed'), TIMEOUTS['nested'], 'opencode')
        live.put('H3X-NEST', 'session', {'before': before, 'after': after.get('sessionId'), 'state': after.get('state'), 'toolExited': after.get('toolExited')})
        conclude(live, 'H3X-NEST', {'a': after.get('sessionId') == before and after.get('state') == 'idle' and not after.get('toolExited')}, [])

    steps = [('H3', h3), ('H3X-REPORT', report), ('H3X-CONFIG', config), ('H3X-SHELL', shell), ('SN1', sn1), ('SN2', sn2),
             ('H3X-EXIT', exits), ('H3X-ENV', env), ('H3X-NEST', nest)]
    run_block(live, 'opencode', selected, steps)


def scope_env_names(agent_id):
    """Each process of the task's scope: whether the key DEVBOX_AGENT_ID is present (key names only).

    Returns (rows, None), or (None, the bounded, redacted reason) when the scope cannot be read."""
    env = {'XDG_RUNTIME_DIR': f'/run/user/{os.getuid()}', 'DBUS_SESSION_BUS_ADDRESS': f'unix:path=/run/user/{os.getuid()}/bus', 'PATH': '/usr/bin:/bin'}
    listed = subprocess.run(['systemctl', '--user', 'list-units', '--all', '--no-legend', '--output=json', 'devbox-accept-agent-' + agent_id + '*.scope'],
                            capture_output=True, text=True, timeout=10, env=env)
    if listed.returncode:
        return None, 'systemctl list-units exit %d: %s' % (listed.returncode, redact_text(listed.stderr, 400))
    units = [row['unit'] for row in json.loads(listed.stdout or '[]')
             if agent_scope_of(agent_id, row['unit']) and row['active'] not in ('inactive', 'failed')]
    if not units:
        return None, 'no live scope of the task'
    rows = []
    for unit in units:
        result = subprocess.run(['systemctl', '--user', 'show', '-p', 'ControlGroup', '--value', unit], capture_output=True, text=True, timeout=10, env=env)
        group = result.stdout.strip()
        if result.returncode or not group.startswith('/'):
            return None, 'systemctl show exit %d: %s' % (result.returncode, redact_text(result.stderr, 400))
        for pid in (Path('/sys/fs/cgroup' + group) / 'cgroup.procs').read_text().split():
            try:
                keys = {entry.split(b'=', 1)[0] for entry in (Path('/proc') / pid / 'environ').read_bytes().split(b'\0') if entry}
                comm = (Path('/proc') / pid / 'comm').read_text().strip()
            except OSError:
                continue
            rows.append({'pid': int(pid), 'comm': comm[:32], 'hasAgentId': b'DEVBOX_AGENT_ID' in keys})
    return rows, None


def sh_unquote(value):
    parts = shlex.split(value)
    if len(parts) != 1:
        raise ValueError('Expected one shell word')
    return parts[0]


def opencode_config(live, task):
    """H3 추가: merged plugin list = baseline list + exactly the start script's plugin. Counts, booleans, hashes only."""
    data = live.home / '.local/share/devbox/accept/agents' / task['id'] / 'start.sh'
    script = data.read_text()
    content = path_dir = None
    for line in script.splitlines():
        if line.startswith('export OPENCODE_CONFIG_CONTENT='):
            content = sh_unquote(line[len('export OPENCODE_CONFIG_CONTENT='):])
        # start.rs:63-72: `export PATH=<dir>:"$PATH"`, or `export PATH="$PATH":<dir>` for a shared folder.
        if line.startswith('export PATH="$PATH":'):
            path_dir = sh_unquote(line[len('export PATH="$PATH":'):])
        elif line.startswith('export PATH=') and line.endswith(':"$PATH"'):
            path_dir = sh_unquote(line[len('export PATH='):-len(':"$PATH"')])
    if content is None or path_dir is None:
        return {'a': None}, ['start.sh has no OPENCODE_CONFIG_CONTENT or PATH line']
    ours = json.loads(content).get('plugin') or []
    worktree = live.get(task['id']).get('worktreePath')
    env = {'HOME': str(live.home), 'PATH': path_dir + ':/usr/local/bin:/usr/bin:/bin', 'LANG': 'C.UTF-8', 'USER': os.environ.get('USER', '')}

    def plugins(extra):
        result = run_checked([str(Path(path_dir) / 'opencode'), 'debug', 'config'], timeout=60, cwd=worktree, env={**env, **extra})
        value = json.loads(result.stdout[:4 * 1024 * 1024])  # parsed in memory only; never stored or sent
        return [str(p) for p in value.get('plugin') or []]
    base = plugins({})
    merged = plugins({'OPENCODE_CONFIG_CONTENT': content})
    h = lambda items: sorted(hashlib.sha256(i.encode()).hexdigest()[:16] for i in items)
    live.put('H3X-CONFIG', 'plugins', {'baseCount': len(base), 'mergedCount': len(merged), 'oursCount': len(ours), 'base': h(base), 'merged': h(merged),
                                       'ours': h(ours), 'oursIsFileUrl': all(o.startswith('file://') and '/opencode-plugin-' in o and o.endswith('.ts') for o in ours)})
    if not base:
        return {'a': None}, [row_text('H3X-CONFIG.noplugins')]
    extra = [p for p in merged if p not in base]
    return {'a': len(ours) == 1 and sorted(merged) == sorted(base + ours) and extra == ours}, []


# --- pi block: H4, K1 추가(보내기 경로), SN2 pi part. ---------------------------------------------------
def pi_block(live, selected, client):
    state = {}

    def ensure(live, tasks, case):
        if 'task' not in state:
            task = live.create(case, 'pi', 'P-TOOLS', 'P-OK')
            tasks.append(task['id'])
            state['task'] = task
            state['launch'], _ = live.watch(case, task['id'], ('idle',), TIMEOUTS['turn'], 'pi')
        return state['task']

    def send_path(live, tasks):
        task = ensure(live, tasks, 'K1X-SEND')
        tid = live.terminal(task['id'])
        version = live.pane.display('#{version}', tid)
        keys = live.pane.show_extended_keys()
        live.put('K1X-SEND', 'tmux', {'version': version, 'extendedKeys': keys})
        sent = live.send('K1X-SEND', 'pi', task['id'], 'P-OK')
        rows, _ = live.watch('K1X-SEND', task['id'], ('idle',), TIMEOUTS['turn'], 'pi')
        lines = live.capture('K1X-SEND', tid, 'pi')
        text = text_for(live.nonce, 'P-OK')
        submitted = any(text in line for line in lines[:-3]) and not any(text in line for line in lines[-3:])
        numbers = [int(x) for x in re.findall(r'\d+', version)[:2]] or [0]
        parts = {'a': tuple(numbers + [0])[:2] >= (3, 5) and 'on' in keys, 'b': sent['result'] == 'accepted' and submitted and went(rows, 'running', 'idle')}
        conclude(live, 'K1X-SEND', parts, [])

    def sn2(live, tasks):
        task = ensure(live, tasks, 'SN2')
        sn2_part(live, 'pi', task['id'], client)

    def h4(live, tasks):
        task = ensure(live, tasks, 'H4')
        parts = h_checks(live, 'H4', 'pi', task, state['launch'])
        reasons = [live_reason('R-TOAST')] + ([row_text('H4.noquit')] if parts.get('b') is None else [])
        conclude(live, 'H4', parts, reasons)

    # M8: one cap for all paths (pi 5): create 1 + K1X-SEND 1, then H4 (no turn), then SN2's four sends last, so only
    # SN2's pi part meets the cap: its last MCP send is kept as `not sent` and SN2's pi part stays partial.
    run_block(live, 'pi', selected, [('K1X-SEND', send_path), ('H4', h4), ('SN2', sn2)])
