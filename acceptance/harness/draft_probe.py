"""Opt-in Windows draft protection checks on a dedicated fresh accept launch."""
import json

from common import dump, require_lock
from evidence import DRAFT_CASES
from update_fixture import debug_port

CHECKS = ('empty', 'prompt', 'reconfirmed', 'preserved', 'cancelled', 'cleared', 'noteOpened', 'mainAgents', 'shortcut', 'mainTools', 'noteStayed')


def run(session):
    require_lock()
    if session.flow_name != 'fresh' or tuple(session.cases) != DRAFT_CASES or session.answers.get('Q0') is not True:
        raise ValueError('Dedicated fresh Windows draft run required')
    port = debug_port(session.token)
    launch = json.loads((session.evidence / 'native-launch-candidate.json').read_text())
    pid = launch['pid']
    if (type(pid) is not int or pid <= 0 or type(launch['cdpPort']) is not int
            or launch['cdpPort'] != port or launch['updateFixture'] not in (None, '')):
        raise ValueError('Dedicated draft launch required')
    first = json.loads((session.evidence / 'sc2-candidate.json').read_text())['firstDataPainted']
    if not first or first[0]['run'] != str(pid) or first[0]['visible'] != 'true':
        raise ValueError('Visible first paint from the owned process required')
    try:
        row = session.native('native-cdp.ps1', timeout=150, Action='draft', Port=port, TimeoutMs=15000,
                             Ownership=session.windows(session.ownership))
    except Exception:
        # Never propagate arbitrary CDP or PowerShell error text to the evidence writer.
        raise RuntimeError('Draft probe transport failed') from None
    # Copy only the exact evidence schema. A missing field or an unexpected value cannot pass.
    valid = (isinstance(row, dict) and set(row) == {'appPid', 'port', 'checks'}
             and type(row['appPid']) is int and row['appPid'] == pid and type(row['port']) is int and row['port'] == port
             and isinstance(row['checks'], dict) and set(row['checks']) == set(CHECKS)
             and all(type(flag) is bool for flag in row['checks'].values()))
    result = row if valid else {'invalidEvidence': True}
    name = 'cases/DRAFT.json'
    dump(session.evidence / name, result)
    ok = valid and all(result['checks'].values())
    session.case_result('DRAFT', 'PASS' if ok else 'FAIL', [name], None if ok else 'Draft checks failed or incomplete',
                        surface='installed-native')
