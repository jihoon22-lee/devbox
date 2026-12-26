"""Dedicated fresh runs. A2 owns the initial launch and the usual A6/A7/M4 teardown owns the last."""
import json
import os
import time

import a8_window as window
from evidence import Unavailable

from common import dump, require_lock


def dedicated(session, case):
    require_lock()
    if (session.flow_name != 'fresh' or session.answers.get('Q0') is not True or
            tuple(session.cases) != ('A1', 'A2', case, 'A6', 'A7', 'M4')):
        raise ValueError('Dedicated fresh run required')
    return json.loads((session.evidence / 'native-launch-candidate.json').read_text())


def sample(launch, trace):
    pid, start = launch.get('pid'), launch.get('startedUtc')
    rows = trace.get('firstDataPainted')
    if (type(pid) is not int or pid <= 0 or not isinstance(start, str) or not start
            or launch.get('cdpPort') != 0 or launch.get('updateFixture') or not launch.get('executable')
            or not isinstance(rows, list) or len(rows) != 1 or rows[0].get('run') != str(pid)
            or rows[0].get('visible') != 'true' or type(rows[0].get('elapsed_ms')) is not int or rows[0]['elapsed_ms'] < 0):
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
