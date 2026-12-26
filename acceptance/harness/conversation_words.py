"""What the rows of a conversation say, for conversation_use.py."""
import re

from conversation_box import require


def body(row):
    return {key: value for key, value in row.items() if key not in ('turn', 'open')}


def replies(rows):
    return [r['text'].strip() for r in rows if r['kind'] == 'answer']


def turn_replies(rows, instruction=None, active=None, many=False):
    events = [r for r in rows if r['kind'] in ('user', 'answer', 'tool')]
    require(events and events[0]['kind'] == 'user' and not any(r['kind'] == 'user' for r in events[1:]), 'delivery')
    user = events[0]
    require(user.get('instruction') and (instruction is None or user['instruction'] == instruction), 'delivery')
    require(user['turn'] and (not active or user['turn'] == active), 'delivery')
    require(all(r['turn'] == user['turn'] and not r['open'] for r in events), 'delivery')
    answers = replies(events)
    # A tool may say a line before it calls something.
    require(many or len(answers) <= 1, 'delivery')
    return answers


def of_the_tool(row):
    """What extensions of a tool tell while it opens. `items` has refused errors and questions."""
    return row['kind'] == 'notice' and not row['turn']


def says_five(text):
    return re.findall(r'\d+|다섯', text or '')[-1:] in (['5'], ['다섯'])


def delegation_call(name, own):
    # Antigravity reads the descriptions of the tools it was offered from files before it calls one.
    return bool(own and name in ('list_targets', 'start_child', 'child_status')
                or re.match(r'(read|view|list|search|find|get)(_|$|[A-Z])', name))


def shape(items):
    """Kinds, lengths and names of tools: enough to see why a check failed, and none of the words."""
    return [f"{i['name'][:40]}/{row.get('own')}" if i['kind'] == 'tool' else f"{i['kind']}:{len(i.get('text') or '')}"
            for row in items for i in [row['body']]]
