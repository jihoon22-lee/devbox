"""Opt-in Windows draft protection checks on a dedicated fresh accept launch."""
import json

from common import dump, require_lock
from evidence import DRAFT_CASES
from update_fixture import debug_port

# Each check becomes true only after all its fixed steps have finished.
STEPS = {
    'empty': ('pages', 'start', 'empty'), 'prompt': ('first', 'prompt'), 'reconfirmed': ('replace', 'reconfirmed'),
    'preserved': ('preserved',), 'cancelled': ('cancelled',), 'cleared': ('clear', 'cleared'),
    'noteOpened': ('noteOpened', 'notePages', 'noteReady'), 'mainAgents': ('mainAgents',),
    'shortcut': ('shortcut',), 'mainTools': ('mainTools',), 'noteStayed': ('noteStayed',),
}
REASONS = {
    'listener', 'pages', 'pageCount', 'noPages', 'singlePage', 'extraPages', 'mainRoute', 'captureRoute',
    'mainSearch', 'captureSearch', 'noteRoute', 'targetIdentity', 'socketAddress',
    'socketConnect', 'socketSend', 'socketReply', 'protocol', 'evaluation', 'invalidReply',
    'window', 'origin', 'windowLabel', 'webviewLabel', 'activation', 'interrupted', 'route', 'identifier', 'visibility',
    'state', 'dialog',
    'field', 'storage', 'timeout', 'captureRead', 'lease', 'revision', 'draftFlag', 'prompt', 'editor', 'shortcut',
    'note', 'script',
}


def valid_evidence(row, pid, port):
    if (not isinstance(row, dict) or type(row.get('appPid')) is not int or row['appPid'] != pid
            or type(row.get('port')) is not int or row['port'] != port):
        return False
    checks = row.get('checks')
    if not isinstance(checks, dict) or checks.keys() != STEPS.keys() or not all(type(flag) is bool for flag in checks.values()):
        return False
    fields = {'appPid', 'port', 'checks'}
    if all(checks.values()):
        return set(row) == fields
    failure = row.get('failure')
    first = next(name for name in STEPS if not checks[name])
    return (set(row) == fields | {'failure'} and isinstance(failure, dict) and set(failure) == {'step', 'reason'}
            and failure['step'] in STEPS[first] and isinstance(failure['reason'], str) and failure['reason'] in REASONS
            and sum(checks.values()) == list(STEPS).index(first))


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
    valid = valid_evidence(row, pid, port)
    result = row if valid else {'invalidEvidence': True}
    name = 'cases/DRAFT.json'
    dump(session.evidence / name, result)
    ok = valid and all(result['checks'].values())
    session.case_result('DRAFT', 'PASS' if ok else 'FAIL', [name], None if ok else 'Draft checks failed or incomplete',
                        surface='installed-native')
