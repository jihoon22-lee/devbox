"""What the rows of a conversation say, for conversation_use.py."""
from conversation_box import require


def replies(rows):
    return [r['text'].strip() for r in rows if r['kind'] == 'answer']


def turn_replies(rows, instruction, active):
    events = [r for r in rows if r['kind'] in ('user', 'answer')]
    require(events and events[0]['kind'] == 'user' and not any(r['kind'] == 'user' for r in events[1:]), 'delivery')
    user = events[0]
    require(user.get('instruction') and user['instruction'] == instruction, 'delivery')
    require(user['turn'] and (not active or user['turn'] == active), 'delivery')
    require(all(r['turn'] == user['turn'] and not r['open'] for r in events), 'delivery')
    answers = replies(events)
    require(len(answers) <= 1, 'delivery')
    return answers


def of_the_tool(row):
    """What extensions of a tool tell while it opens. `items` has refused errors and questions."""
    return row['kind'] == 'notice' and not row['turn']
