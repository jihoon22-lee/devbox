"""What the two tools of fake_turns.py have in common: the runs of a conversation, what they wait for, and commands."""

import os
import re
import signal
import subprocess
import tempfile
import threading
import time
import uuid

WORDS = re.compile(r"(run|write|slow|log|fail|later|bg|stay): (.*)", re.DOTALL)


def new_id(prefix=None):
    return f"{prefix}_{uuid.uuid4().hex[:26]}" if prefix else str(uuid.uuid4())


def now(seconds=None):
    return time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(seconds))


def words(*texts):
    return [{"type": "content", "content": {"type": "text", "text": text}} for text in texts]


class Stopped(Exception):
    """The run was stopped while it waited."""


class Declined(Exception):
    """The user turned down what was asked."""


class Failed(Exception):
    """The provider answered with an error."""


def still_run(groups):
    """Whether a process of these groups does. One that is dead and not collected does not."""
    for name in filter(str.isdigit, os.listdir("/proc") if groups else []):
        try:
            with open(f"/proc/{name}/stat", encoding="utf-8", errors="replace") as file:
                state, _, group = file.read().rsplit(") ", 1)[1].split()[:3]
        except OSError:  # it has ended meanwhile
            continue
        if int(group) in groups and state not in "ZX":
            return True
    return False


class Command:
    """A command in a process group of its own. It is not collected, so its number stays its own until the fake ends."""

    def __init__(self, fake, command, folder, ended=None):
        self.code = None  # once it is over
        self.output = tempfile.TemporaryFile()
        start = time.monotonic()
        self.process = subprocess.Popen(
            ["bash", "-c", command],
            cwd=folder,
            stdin=subprocess.DEVNULL,
            stdout=self.output,
            stderr=subprocess.STDOUT,
            start_new_session=True,
        )
        fake.commands.append(self)

        def wait():
            end = os.waitid(os.P_PID, self.process.pid, os.WEXITED | os.WNOWAIT)
            with fake.changed:
                self.seconds = round(time.monotonic() - start)
                self.code = end.si_status if end.si_code == os.CLD_EXITED else 128 + end.si_status
                fake.changed.notify_all()
                if ended:
                    ended()

        threading.Thread(target=wait, daemon=True).start()

    def printed(self):
        self.output.seek(0)
        return self.output.read().decode(errors="replace")

    def kill(self):
        """Also what it started and left running."""
        try:
            os.killpg(self.process.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass


class Run:
    """One answer: to the prompt with this id, or one the tool starts by itself."""

    def __init__(self, text, prompt=None):
        self.text, self.prompt = text, prompt  # the prompt that is still to be answered
        self.own = prompt is None  # what is done now is not for a prompt
        self.more = []  # what was said into it
        self.stopped = None  # why, once it is
        self.silent = False
        self.asking = False
        self.calls = self.input = 0  # what is counted for the prompt


class Talk:
    """An open conversation. One thread makes its answers, one after another, and holds the lock of the fake unless
    it waits, so what stops a run always finds it at a wait. With no other run before it a run is under way from the
    moment it is asked for, so what comes right behind it finds it."""

    CANCELLED = {"stopReason": "cancelled"}  # the reply to a prompt that nothing was done for

    def __init__(self, fake, id, folder):
        self.fake, self.id, self.folder = fake, id, folder
        self.run, self.queue = None, []  # the run under way, and those that wait for its end
        self.closed = self.dead = False
        self.after = []  # what the tool does by itself once the turn is over
        self.subagents = {}
        self.count = self.used = 0  # calls of the model
        threading.Thread(target=self.work, daemon=True).start()

    def work(self):
        with self.fake.changed:
            while True:
                self.fake.changed.wait_for(lambda: self.run or self.closed)
                if self.run is None:
                    return
                self.answer(self.run)
                self.over("done")
                self.run = self.queue.pop(0) if self.queue else None
                for seconds, text in self.after:
                    self.wake(seconds, text)
                self.after = []
                self.fake.changed.notify_all()

    def begin(self, run):
        if self.closed or self.dead:
            return
        if self.run is None:
            self.run = run
        else:
            self.queue.append(run)
        self.fake.changed.notify_all()

    def wake(self, seconds, text):
        def sleep():
            time.sleep(seconds)
            with self.fake.changed:
                self.begin(Run(text))

        threading.Thread(target=sleep, daemon=True).start()

    def keep(self, text):
        texts = self.fake.folder.conversations()[self.id]["texts"]
        self.fake.folder.keep(self.id, texts=[*texts, text])
        return not texts

    def over(self, state):
        """A turn has ended, before anyone hears of it."""

    def close(self):
        """Not recorded with a prompt that is open: it is over, and never as if it had been done."""
        self.closed = True
        self.turn_away()
        self.queue.clear()
        self.halt("close")

    def waiting(self):
        """The prompts that wait for the end of a run."""
        return [run for run in self.queue if run.prompt is not None]

    def turn_away(self):
        """Answers those that wait: nothing is done for them. Were there any?"""
        waiting = self.waiting()
        self.queue = [run for run in self.queue if run not in waiting]
        for run in waiting:
            self.fake.result(run.prompt, self.CANCELLED)
        return bool(waiting)

    def halt(self, why):
        if self.run and not self.run.stopped:
            self.run.stopped = why
        self.fake.changed.notify_all()

    # What an answer does while it holds the lock

    def until(self, ready, seconds=None):
        """Waits. The only place where a run is stopped."""
        run = self.run
        self.fake.changed.wait_for(lambda: run.stopped or ready(), seconds)
        if run.stopped:
            raise Stopped

    def pause(self, seconds):
        self.until(lambda: False, seconds)

    def update(self, kind, /, **fields):
        if not (self.run and self.run.silent):
            self.fake.update(self.id, kind, fields)

    def request(self, id, method, **params):
        """Asks the client. The result it answers with, None for an error."""
        self.fake.requests[id] = None
        self.fake.write({"jsonrpc": "2.0", "id": id, "method": method, "params": {"sessionId": self.id, **params}})
        self.run.asking = True
        try:
            self.until(lambda: self.fake.requests[id])
        except Stopped:
            self.taken_back(id)
            raise
        finally:
            self.run.asking = False
            answer = self.fake.requests.pop(id)
        return answer.get("result")

    def act(self, text):
        if self.run.stopped:
            raise Stopped
        self.play(text)

    def play(self, text):
        known = WORDS.fullmatch(text)
        if known:
            getattr(self, "on_" + known[1])(known[2])
        elif text in ("ask", "die", "/compact"):
            getattr(self, "on_" + text.strip("/"))()
        else:
            self.say(f"echo: {text}")

    def full(self):
        """How much of its context the conversation fills after this call of the model."""
        return 1020 + self.count

    def say(self, *pieces, pause=0.0):
        """A message of the model, with a wait after every piece but the last."""
        self.message()
        for at, piece in enumerate(pieces):
            if at:
                self.pause(pause)
            self.chunk(piece)
        self.counted()

    def on_slow(self, seconds):
        ticks = max(1, round(float(seconds) * 10))
        self.say(*(f"tick{n} " for n in range(ticks)), "", pause=0.1)

    def on_log(self, seconds):
        self.message()
        self.chunk("before ")
        self.fake.write_line("plugin: a line that is no message")
        self.pause(float(seconds))
        self.chunk("after")
        self.counted()

    def on_later(self, rest):
        seconds, _, text = rest.partition(" ")
        self.after.append((float(seconds), text))
        self.say("later")

    def on_run(self, command):
        self.shell(command)
        self.go_on("ran")

    def on_bg(self, command):
        self.shell(command, background=True)
        self.go_on("started")

    def ended(self, command):
        """The tool is told how its command in the background ended, and answers that."""
        self.begin(Run(command.printed().strip() or "done"))

    def place(self, name):
        path = os.path.join(self.folder, name)
        if not os.path.exists(path):
            return path, None
        with open(path, encoding="utf-8") as file:
            return path, file.read()


class Kept(Talk):
    """The talk of a tool that tells an old conversation again. The record has its turns, {"id", "state", "items"}
    each, and an item is {"user"}, {"answer"} or the {"call"} as it is by now. It is written when the user says
    something, where a run waits after a call has changed, and at the end of a turn: not while an answer grows."""

    ALONE = True  # what another process writes meanwhile is lost; else `turns` are only those of this one

    def __init__(self, fake, id, folder):
        self.turns = fake.folder.conversations()[id].get("turns", []) if self.ALONE else []
        self.turn, self.unwritten = None, False  # the open one, and whether a call has changed since
        self.calls = {}  # those of this process, by their id
        super().__init__(fake, id, folder)

    def write(self):
        self.unwritten = False
        self.fake.folder.keep(self.id, self.put)

    def put(self, kept):
        if self.ALONE:
            kept["turns"] = self.turns
            return
        own = {turn["id"]: turn for turn in self.turns}
        turns = [own.pop(turn.get("id"), turn) for turn in kept.get("turns", [])]
        kept["turns"] = [*turns, *own.values()]

    def note(self, item):
        if self.turn is None:
            self.turn = {"id": new_id(), "state": "running", "items": []}
            self.turns.append(self.turn)
        self.turn["items"].append(item)

    def keep(self, text):
        first = super().keep(text)
        self.note({"user": text})
        self.write()
        return first

    def over(self, state):
        if self.turn:
            self.turn["state"], self.turn = state, None
            self.write()

    def update(self, kind, /, **fields):
        if kind == "agent_message_chunk":
            last, text = self.turn["items"][-1] if self.turn else {}, fields["content"]["text"]
            if last.get("of") == fields["messageId"]:
                last["answer"] += text
            else:  # what sets it apart from the text before it is not a part of it
                self.note({"answer": text.removeprefix("\n\n"), "of": fields["messageId"]})
        elif kind in ("tool_call", "tool_call_update"):
            self.note_call(fields)
        super().update(kind, **fields)

    def note_call(self, fields):
        call = self.calls.get(fields["toolCallId"])
        if call is None:
            call = self.calls[fields["toolCallId"]] = {}
            self.note({"call": call})
        call.update(fields)
        self.unwritten = True

    def until(self, ready, seconds=None):
        if self.unwritten:
            self.write()
        super().until(ready, seconds)

    def request(self, id, method, **params):
        self.write()
        return super().request(id, method, **params)
