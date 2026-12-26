"""Dedicated fresh runs. A2 owns the initial launch and the usual A6/A7/M4 teardown owns the last."""
import json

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
