"""Dedicated fresh runs. A2 owns the initial launch and the usual A6/A7/M4 teardown owns the last."""
import json
import os
import re
import time
from pathlib import Path

import fixture
from update_fixture import debug_port
from view_fixture import VIEWS, run_definitions

import a8_window as window
from evidence import Unavailable, visible_paint

from common import dump, error_evidence, require_lock, update_manifest
from draft_probe import REASONS

VIEW_STEPS = {
    'chatView': ('chatStart', 'chatReserve', 'chatEnd'),
    'chatReturn': ('chatReturn',),
    'noteView': ('note100', 'note125', 'note150'),
    'runView': ('runView',),
}


def dedicated(session, case):
    require_lock()
    if (session.flow_name != 'fresh' or session.answers.get('Q0') is not True or
            tuple(session.cases) != ('A1', 'A2', case, 'A6', 'A7', 'M4')):
        raise ValueError('Dedicated fresh run required')
    return json.loads((session.evidence / 'native-launch-candidate.json').read_text())


def sample(launch, trace):
    pid, start = launch.get('pid'), launch.get('startedUtc')
    rows = trace.get('firstDataPainted')
    if (not isinstance(start, str) or not start
            or launch.get('cdpPort') != 0 or launch.get('updateFixture') or not launch.get('executable')
            or not visible_paint(pid, rows)):
        raise ValueError('One visible paint of the uninstrumented launch required')
    return dict(pid=pid, startedUtc=start, ms=rows[0]['elapsed_ms'])


def measurement(values):
    ordered = sorted(values)
    return dict(sets=[dict(set=0, samples=[dict(index=i, ms=x) for i, x in enumerate(values)])],
                p50=ordered[(len(values) - 1) // 2], p95=ordered[(95 * len(values) - 1) // 100])


def first_view(session, win, sc2):
    record = dedicated(session, 'firstView')
    initial = sample(record, sc2)
    exe = record['executable']
    seen = {(initial['pid'], initial['startedUtc'])}
    launches = []
    for _ in range(20):
        stop = win.stop_owned()
        if stop.get('stopped') is not True or stop.get('pids') != [record['pid']] or win.assert_stopped().get('stopped') is not True:
            raise ValueError('Cold start needs the previous owned process to exit')
        record = win.launch()
        key = (record['pid'], record['startedUtc'])
        if record['executable'] != exe or key in seen:
            raise ValueError('Repeated or changed launch')
        seen.add(key)
        launches.append(sample(record, win.sc2(record)))
    row = measurement([item['ms'] for item in launches])
    path = 'cases/firstView.json'
    dump(session.evidence / path, dict(sha=session.args.candidate_sha, initial=initial, launches=launches,
                                       rows={'first-view': row, 'sc2-first': row}))
    ok = row['p95'] <= 2200
    session.case_result('firstView', 'PASS' if ok else 'FAIL', [path], None if ok else 'First view over 2200 ms',
                        surface='installed-native', p50=row['p50'], p95=row['p95'])


def read_process(proc, daemon, page_size):
    """One /proc read binds utime+stime, starttime and resident pages to one process."""
    text = (proc / str(daemon['pid']) / 'stat').read_text()
    stat = window.parse_stat(text)
    fields = text.rsplit(')', 1)[1].split()
    if stat['pid'] != daemon['pid'] or stat['start'] != daemon['start'] or fields[0] in ('Z', 'X'):
        raise ValueError('Daemon identity changed')
    return int(fields[11]) + int(fields[12]), int(fields[21]) * page_size


def sample_idle(read, check_window, hz, clock=time):
    check_window()
    initial, rss = read()
    start = clock.monotonic()
    previous = initial
    rows = []
    for second in range(1, 601):
        clock.sleep(max(0, start + second - clock.monotonic()))
        ticks, size = read()
        elapsed = clock.monotonic() - start
        if ticks < previous or size <= 0 or not second <= elapsed < second + 1:
            raise ValueError('Incomplete idle sample')
        rows.append(dict(elapsed=elapsed, ticks=ticks, rssBytes=size))
        previous = ticks
        check_window()
    return dict(initialTicks=initial, initialBytes=rss, hz=hz, samples=rows, elapsed=elapsed,
                cpuPercent=(ticks - initial) * 100 / hz / elapsed, peakBytes=max(rss, max(r['rssBytes'] for r in rows)))


def quiet_projects(rpc, expected):
    projects = rpc('projects.list')['items']
    if len(projects) != len(expected) or {p['id']: p['path'] for p in projects} != expected:
        raise ValueError('Unexpected registered projects')
    if rpc('agents.list')['items'] != [] or any(rpc('runtime.runs', {'projectId': pid, 'limit': 1})['items'] != [] for pid in expected):
        raise ValueError('Tasks or runs present during idle measurement')


def tray_state(answer, pid):
    if (not answer or answer.get('event') != 'state' or answer.get('why') or answer.get('tray', 0) < 1 or answer.get('visible') != 0
            or answer['state']['pid'] != pid or answer['state']['visible'] is not False):
        raise ValueError('Owned app did not stay in the tray')


def idle16(session, win, sc2, proof, unit_state):
    launch = dedicated(session, 'idle16')
    sample(launch, sc2)
    owned = session.load()
    if owned.get('pfCase') != 'idle16' or len(owned['projectPaths']) != 16:
        raise ValueError('Expected 16 owned project directories')
    daemon = window.daemon_identity(proof, unit_state(window.UNIT))
    page_size = os.sysconf('SC_PAGE_SIZE')
    read = lambda: read_process(window.PROC, daemon, page_size)
    quiet_projects(session.rpc, {})
    ticks, size = read()
    zero = dict(projects=0, state='before registration', ticks=ticks, rssBytes=size)
    ids = {session.rpc('projects.add', {'path': path})['id']: path for path in owned['projectPaths'].values()}
    if len(ids) != 16:
        raise ValueError('Duplicate project')
    quiet_projects(session.rpc, ids)
    agent = window.Agent(win.window_agent(800))
    try:
        ready = agent.reply(20, 'ready')
        if window.ready_problem(ready, launch):
            raise ValueError('Owned visible app required')
        if window.Gate(agent, time, time.monotonic()).wait('idle16', 'close'):
            raise Unavailable('No idle window for the tray action')
        _, answer, _ = agent.ask('close', 5)
        if window.step_problem('close', answer, ready):
            raise Unavailable('Could not confirm tray state')
        time.sleep(window.SETTLE)
        report = sample_idle(read, lambda: tray_state(agent.ask('state', 3)[1], launch['pid']), os.sysconf('SC_CLK_TCK'))
    finally:
        try:
            agent.ask('end', 3)
        finally:
            agent.process.close(window.CLOSE_SECONDS)
    quiet_projects(session.rpc, ids)
    if window.daemon_identity(proof, unit_state(window.UNIT)) != daemon:
        raise ValueError('Daemon changed during idle measurement')
    cpu, mb = report['cpuPercent'], report['peakBytes'] / 1_000_000
    rows = {'idle-cpu': measurement([cpu]), 'idle-rss': measurement([mb])}
    path = 'cases/idle16.json'
    dump(session.evidence / path, dict(sha=session.args.candidate_sha, daemon=daemon, zero=zero, projects=16, tasks=0,
                                       tray=True, measurement=report, rows=rows))
    ok = cpu <= 0.5 and mb <= 60
    session.case_result('idle16', 'PASS' if ok else 'FAIL', [path], None if ok else 'Idle CPU or RSS over budget',
                        surface='installed-native', cpuPercent=cpu, peakBytes=report['peakBytes'])


def tray_return(win, launch):
    """A8's gated close and second start hand over to the original process."""
    agent = window.Agent(win.window_agent(window.AGENT_SECONDS))
    gate = window.Gate(agent, time, time.monotonic())
    try:
        ready = agent.reply(20, 'ready')
        if window.ready_problem(ready, launch):
            raise ValueError('Owned chat window required')
        for command in ('close', 'launch'):
            if gate.wait('chatView', command):
                raise Unavailable('No idle window for chat handover')
            _, answer, _ = agent.ask(command, window.TIMEOUTS[command])
            if window.step_problem(command, answer, ready):
                raise ValueError('Chat tray handover failed')
    finally:
        try:
            agent.ask('end', 3)
        finally:
            agent.process.close(window.CLOSE_SECONDS)


def owned_chat(session, project):
    tasks = session.rpc('agents.list')['items']
    if not tasks:
        return None
    if len(tasks) != 1:
        raise ValueError('Unexpected task count')
    task = tasks[0]
    if (not re.fullmatch('a[0-9a-f]{32}', task['id']) or task['profile'] != 's7-chat' or task['mode'] != 'chat'
            or task['projectId'] != project['id'] or task['workdir'] != project['path'] or task['location'] != 'project'
            or task['worktreePath'] is not None or task['prompt'] != 's7-instruction'):
        raise ValueError('Unexpected chat identity')

    return task


def record_chat(session, project, *, mcp_owner=None):
    """Only the single synthetic project task just opened by the view belongs in ordinary teardown."""
    if mcp_owner is not None:
        # An agents.list reply can itself update the manifest, even on the
        # final observation after a helper timeout.
        session.mcp_owner.read(session.ownership)
    task = owned_chat(session, project)
    if not task:
        if mcp_owner is not None:
            session.mcp_owner.read(session.ownership)
        return None

    def record(owned):
        if mcp_owner is not None:
            # A pending UI operation may be observed before the host opens.
            # Only the same task may later supply its generation for cleanup.
            fixture.validate_plan(owned)
            detail = task.get('chat') or {}
            generation = detail.get('generation')
            if (type(generation) is int and generation == 0 and task.get('state') == 'preparing'
                    and detail.get('process') == 'starting'):
                generation = None  # reservation only, no socket yet
            if (owned.get('mcpApps') is not True or owned['token'] != mcp_owner
                    or owned['projectIdByName'] != {'P-TOOLS': project['id']}
                    or owned['projectIds'] != [project['id']] or owned['projectPaths']['P-TOOLS'] != project['path']
                    or owned['agentIds'] not in ([], [task['id']])
                    or task.get('delegatedBy') is not None or task.get('imported') or task.get('wasChat')
                    or generation is not None and (type(generation) is not int or generation != 1)
                    or owned.get('chatGeneration') not in (None, generation)):
                raise ValueError('Unexpected MCP Apps chat ownership')
            owned['agentIds'] = [task['id']]
            if generation is not None:
                owned['chatGeneration'] = generation
            return
        if (owned.get('pfCase') != 'chatView' or owned['projectIdByName'].get('P-TOOLS') != project['id']
                or owned['projectPaths']['P-TOOLS'] != project['path'] or owned['agentIds']):
            raise ValueError('Unexpected chat ownership')
        owned['agentIds'].append(task['id'])
        owned['chatGeneration'] = (task.get('chat') or {}).get('generation')
    if mcp_owner is not None:
        session.mcp_owner.record_chat(session.ownership, record)
    else:
        update_manifest(session.ownership, record)
    return task


def view(session, win, case, trace):
    if case not in VIEWS:
        raise ValueError('Unknown view')
    launch = dedicated(session, case)
    m = session.load()
    port = debug_port(session.token)
    pid = launch['pid']
    paint = trace.get('firstDataPainted')
    if (m.get('pfCase') != case or type(pid) is not int or pid <= 0 or launch['cdpPort'] != port or launch['updateFixture']
            or not isinstance(paint, list) or len(paint) != 1 or paint[0].get('visible') != 'true' or paint[0].get('run') != str(pid)):
        raise ValueError('Expected the visible dedicated view launch')
    fixture.verify_staged(m)
    if case in ('chatView', 'runView'):
        quiet_projects(session.rpc, {})
        path = m['projectPaths']['P-TOOLS']
        project = session.rpc('projects.add', {'path': path})
        quiet_projects(session.rpc, {project['id']: path})
    if case == 'runView':
        for params in run_definitions(m):
            session.rpc('runtime.define', params)

    def check(expected):
        try:
            row = session.native('native-cdp.ps1', Action='draft', Port=port, Ownership=session.windows(session.ownership), timeout=100)
        except Exception:
            raise RuntimeError('View transport failed') from None
        message = 'Guarded view could not confirm ' + expected
        if (not isinstance(row, dict) or type(row.get('appPid')) is not int or type(row.get('port')) is not int
                or row['appPid'] != pid or row['port'] != port or row.get('case') != expected):
            raise ValueError(message)
        fields = {'appPid', 'port', 'case', 'checked'}
        if row.keys() == fields and row['checked'] is True:
            return
        failure = row.get('failure')
        if (row.keys() != fields | {'failure'} or row['checked'] is not False
                or not isinstance(failure, dict) or failure.keys() != {'step', 'reason'}
                or failure['step'] not in ('pages', *VIEW_STEPS[expected])
                or not isinstance(failure['reason'], str) or failure['reason'] not in REASONS):
            raise ValueError(message)
        # chatReturn belongs to chatView. Keep only the closed vocabulary, never a CDP reply.
        error = ValueError(f"{message} (step={failure['step']}, reason={failure['reason']})")
        name = 'cases/' + case + '-error.json'
        dump(session.evidence / name, dict(error_evidence(error), case=expected, failure=failure))
        session.case_result(case, 'FAIL', [name], str(error), surface='installed-native', viewFailure=failure)
        raise error

    try:
        check(case)
    finally:
        if case == 'chatView':
            task = record_chat(session, project)
    result = dict(case=case, checked=True, appPid=pid, port=port)
    if case == 'chatView':
        if not task or task['state'] != 'idle' or (task.get('chat') or {}).get('waiting') != 1:
            raise ValueError('Expected the completed chat with one queued instruction')
        tray_return(win, launch)
        check('chatReturn')
        returned = owned_chat(session, project)
        if (not returned or returned['id'] != task['id'] or returned['state'] != 'idle'
                or (returned.get('chat') or {}).get('waiting') != 1):
            raise ValueError('Changed task or queue after handover')
        log = Path(m['fixtureRoot']) / 'sent'
        if log.is_symlink() or not log.is_file() or log.stat().st_size > 1000:
            raise ValueError('Expected a bounded instruction count')
        sent = log.read_bytes()
        result.update(instructions=sent.count(b'I'), refusals=sent.count(b'R'), missingRows=0, paused=True,
                      positionWithinOnePixel=True, trayHandover=True, coldRestart='NOT_RUN')
        if sent != b'IR':
            raise ValueError('Expected one instruction followed by one refusal')
    elif case == 'noteView':
        result.update(scales=[100, 125, 150], dateEditor=True, menuFocus=True, tableBodyRoundTrip=True)
    else:
        result.update(sameNameOwners=True, missedPolicy='skip', noticeTarget='personal/task/s7-same', windowsBanner='NOT_RUN')
    fixture.verify_staged(m)
    name = 'cases/' + case + '.json'
    dump(session.evidence / name, result)
    session.case_result(case, 'PASS', [name], surface='installed-native', checks=result)
