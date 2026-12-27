"""What may stand in the answers of a real tool, and what the record may keep of them."""
from collections import Counter
from pathlib import Path
import unittest
from unittest.mock import Mock

import conversation_use as use
from conversation_box import LIMIT, Stop


class Words(unittest.TestCase):
    def test_no_stop_without_room_for_it(self):
        chat = use.Journey(Mock(root=Path('/x')), 'claude', Counter(claude=LIMIT['claude']))
        chat.close, chat.send = Mock(), Mock()
        self.assertEqual(chat.stop(), 'budget')
        self.assertEqual((chat.close.call_count, chat.send.call_count), (1, 0))

    def test_the_last_step_is_for_tools_that_stay_out_of_the_terminal(self):
        for tool, verdict in [('claude', None), ('codex', 'PASS')]:
            chat = use.Journey(Mock(root=Path('/x'), sha='a'), tool, Counter())
            chat.number, chat.cid = 7, 'old'
            chat.open = Mock(side_effect=lambda: self.assertIsNone(chat.cid))
            chat.close, chat.send = Mock(), Mock(return_value='ok')
            if verdict:
                self.assertEqual(chat.step(7)['verdict'], verdict)
            else:
                with self.assertRaises(Stop):
                    chat.step(7)

    def test_only_what_extensions_tell_at_opening_may_come_between_instructions(self):
        said = dict(kind='notice', text='loaded', turn=None, open=False)
        known = [said, dict(kind='answer', text='one', turn='t1', open=False)]
        for more, ok in (([], True), ([said], True), ([said | dict(turn='t2')], False),
                         ([dict(kind='answer', text='two', turn=None, open=False)], False)):
            c = Mock(visible=known, items=Mock(return_value=known + more))
            with self.subTest(more=more):
                if ok:
                    use.Journey.verify_timeline(c)
                    self.assertEqual(c.visible, known + more)
                else:
                    self.assertRaisesRegex(use.Stop, 'delivery', use.Journey.verify_timeline, c)
        c = Mock(visible=known, items=Mock(return_value=[said]))
        self.assertRaisesRegex(use.Stop, 'delivery', use.Journey.verify_timeline, c)
        # A resumed conversation that shows nothing but that was not replayed: it is asked.
        self.assertFalse(use.Journey.check_history(c))

    def test_the_first_step_takes_only_a_model_the_tool_offers(self):
        cap = dict(state='ready', version='1.2.3', permissions=[dict(value='ask')], models=[dict(value='a/B C')])
        for words, ok in ((('a/B', 'C'), True), ((), True), (('a/B',), False)):
            c = Mock(settings=dict(permission='ask'), marker='m', send=Mock(return_value='m'))
            c.work.iterdir.return_value, c.box.rpc.return_value = [], cap
            with self.subTest(words=words):
                if ok:
                    use.Journey.first(c, *words)
                    self.assertEqual(c.settings, dict(permission='ask') | (dict(model='a/B C') if words else {}))
                else:
                    self.assertRaisesRegex(use.Stop, 'settings', use.Journey.first, c, *words)
                    c.open.assert_not_called()
