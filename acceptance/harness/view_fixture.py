"""Private, fixed inputs for the three installed views."""
import hashlib
import json
from pathlib import Path

VIEWS = ('chatView', 'noteView', 'runView')
# Only the synthetic protocol. No interpreter for commands, templates or incoming text.
# The daemon requires a direct tool command. Keep isolation and no bytecode in the shebang.
TOOL = '''#!/usr/bin/python3 -IB
import json, sys
from pathlib import Path
root = Path(__file__).parent
sys.path.insert(0, str(root))
from words import respond
script = json.loads((root / 'script.json').read_text())
for line in sys.stdin:
    for reply in respond(json.loads(line), script, root):
        print(json.dumps(reply), flush=True)
'''
WORDS = '''def event(kind, **value):
    return {'event': {'type': kind, 'value': value}}


def respond(message, script, root):
    if 'probe' in message:
        yield {'probed': script['probe']}
    elif 'open' in message:
        opened = message['open']
        conversation = (opened.get('conversation') or {}).get('id') or opened['fresh']
        yield event('opened', conversation=conversation, version='1.0.0', replaced=False)
        yield event('reported', model='synthetic')
    elif 'close' in message:
        raise SystemExit
    elif 'command' in message:
        cmd = message['command']
        turn, request = 's7-turn', 's7-request'
        folder = str(root / 'P-TOOLS')
        if cmd['type'] in ('instruct', 'steer'):
            with (root / 'sent').open('ab') as log:
                log.write(b'I')
            if cmd['type'] != 'instruct' or cmd['content'].get('text') != script['instruction']:
                raise ValueError('Unexpected instruction')
            yield event('accepted', instruction=cmd['id'])
            yield event('turnStarted', turn=turn, by='user', quiet=False)
            ask = dict(type='permission', action='command', subject=script['subject'], folder=folder, files=[])
            yield event('item', key=request, turn=turn, open=True,
                        body=dict(kind='request', id=request, ask=ask, answers=['allowOnce', 'refuse'],
                                  complete=True, state=dict(type='open')))
        elif cmd['type'] == 'answer' and cmd['request'] == request and cmd['answer'].get('choice') == 'refuse':
            with (root / 'sent').open('ab') as log:
                log.write(b'R')
            yield event('requestClosed', request=request)
            for i, text in enumerate(script['rows']):
                yield event('item', key='s7-row-' + str(i), turn=turn, open=False,
                            body=dict(kind='answer', text=text, questions=[]))
            yield event('turnEnded', turn=turn, end=dict(type='completed'))
        else:
            raise ValueError('Unexpected synthetic command')
'''
SCRIPT = json.dumps(dict(instruction='s7-instruction', subject='s7-never-run',
                         rows=['s7-answer-%02d\n\n' % i + '\n'.join('- fixed line %02d' % j for j in range(12)) for i in range(6)],
                         probe=dict(type='ready', version='1.0.0', models=[dict(value='synthetic', label='synthetic',
                                    efforts=[], isDefault=True)], support=[['approval','yes'], ['resume','yes']])))
TABLE = dict(version=1, id='check', fields=[dict(key='due', type='date', name='Due')],
             views=[dict(id='all', name='전체', type='table', columns=['due'], filters=[], sort=[])])


def files(case):
    if case == 'chatView':
        return {'synthetic': TOOL, 'words.py': WORDS, 'script.json': SCRIPT}
    if case == 'noteView':
        return {'s7-table.md': '# s7\n\n~~~devbox-db\n' + json.dumps(TABLE) + '\n~~~\n\ns7-body\n',
                's7-row.md': '---\ntitle: s7-row\ndevbox-row: check/s7\ndue: 2026-12-26\n---\ns7\n'}
    return {}


def pins(root, vault, case):
    folder = Path(vault if case == 'noteView' else root)
    return {name: dict(path=str(folder / name), sha256=hashlib.sha256(text.encode()).hexdigest(),
                       mode=0o700 if name == 'synthetic' else 0o600)
            for name, text in files(case).items()}


def chat_profile(root):
    return dict(id='s7-chat', label='s7 chat', hooks='synthetic', command=f'{root}/synthetic --fixed')


def run_definitions(m):
    # Save only. No confirmation of schedule use and no runtime.start for this ID.
    owner = dict(kind='personal')
    return [dict(owner=owner, saveTo='thisPc', **{'def': row}) for row in (
        dict(kind='task', id='s7-same', command='true', cwd=m['projectPaths']['P-TOOLS'], dependsOn=[],
             env={}, target='linux', worktree=None, secrets=[]),
        dict(kind='schedule', id='s7-skip', task='s7-same', cron='0 9 15 6 *', tz=None, missed='skip'))]
