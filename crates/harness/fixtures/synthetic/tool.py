#!/usr/bin/env python3
"""The synthetic tool: a scripted stand-in for an agent tool, for tests.

    tool.py <script.json> (--session-id <id> | --resume <id>) [--folder <work folder>]

The script is [{"on": <line>, "do": [<action>, ...]}]. Each line received takes the first entry
left with the same "on" (probe, open, instruct, steer, answer, interrupt, set, compact, endWork,
close);
without one, the default happens. An action {"flood": bytes, "piece": bytes} appends text in pieces
(16 KiB without "piece"), and {"waitFor": path} goes on once that file is there. In the text of an
event "$now" stands for the Unix time in milliseconds at which its line is written. What was
received is appended to <script.json>.received.jsonl, and what has to survive a restart is kept in
<script.json>.state.json.

With an entry {"on": "words", "commands": [...], "models": [...]} (see `words.py`) an instruction
that no entry takes is read for its first word, the same ones `fake-codex.py` knows: `run: <command>`,
`patch: <file>`, `edit: <file>` (a line more, without asking), `images` (it takes none), `ask`,
`slow: <seconds>`, `fail: <text>`, `compact`, `many: <n>`, `stay: <seconds>`, `say: <file>`; anything
else is only echoed. A turn that was not interrupted or failed ends with the answer
`echo: <instruction>`. Lines are read while a word works. Each conversation then keeps its own
<script.json>.<id>.state.json, and every received line says the work folder. "past" there are
{"id", "folder", "title", "items"} each: conversations that can be opened again in their folder.

With `--resume` it is the tool in a terminal when it is on a screen, or when its first line is no
object: every line is answered once, until `exit` or the end of the input. A process that opens a
conversation another one has open leaves a line in overlap.log beside the script.
"""

import json
import os
import signal
import subprocess
import sys
import time

# Nothing is to appear beside the fixtures.
sys.dont_write_bytecode = True
from words import Words, now_ms  # noqa: E402
import asker  # noqa: E402  (`words` has put its folder on the path)

FLOOD_CHUNK = 16 * 1024
# The items an `append` can add to.
TEXT_KINDS = ("answer", "thinking", "plan", "command", "tool")
# What `{"probe":true}` is answered with when the script says nothing.
PROBED = {
    "type": "ready",
    "version": "1.0.0",
    "models": [
        {"value": "small", "label": "small", "efforts": ["low", "high"], "isDefault": True},
        {"value": "large", "label": "large", "efforts": [], "isDefault": False},
    ],
    "support": [
        *([item, "yes"] for item in (
            "approval", "question", "interrupt", "steer", "resume", "history", "commands",
            "context", "compact", "work")),
        ["delegation", "unknown"],
    ],
}


class Tool(Words):
    probed = PROBED

    def __init__(self, path, arguments):
        self.received = path + ".received.jsonl"
        self.state_path = path + ".state.json"
        with open(path, encoding="utf-8") as file:
            self.script = json.load(file)
        self.arguments = arguments
        self.generation = 1
        self.turns = 0
        self.turn = None  # the open one
        self.items = {}  # open ones, oldest first: key -> (turn, kind)
        self.values = {}
        self.floods = {}  # how many a turn has had
        self.hanging = False
        self.path = path
        self.words = next((entry for entry in self.script if entry["on"] == "words"), None)
        asked = arguments[arguments.index("--folder") + 1] if "--folder" in arguments else None
        self.folder = asked or os.getcwd()
        if self.words is None:
            self.load(self.state_path)
        else:
            self.script.remove(self.words)
            # Which conversation's state it is shows at `open`.
            self.state = {"conversation": None, "accepted": [], "model": None}
        self.now = {}  # the settings in use
        self.quiet = False  # in a compaction, after which the context is not known
        self.buffer = bytearray()  # read and not yet a whole line
        self.eof = False
        self.later = []  # lines that wait for the word to end
        self.answers = {}  # by request
        self.stream = None  # the answer that a steer adds to
        self.stays = {}  # commands that outlive their turn, by process
        self.held = {}  # the lock of each conversation it has open
        self.asker = asker.Injected("socket")
        self.typed = None  # whether a user types to it, once a line has come

    def load(self, path, conversation=None):
        self.state_path = path
        try:
            with open(path, encoding="utf-8") as file:
                self.state = json.load(file)
        except FileNotFoundError:
            known = conversation if self.was_there(conversation) else None
            self.state = {"conversation": known, "accepted": [], "model": None}

    def state_of(self, conversation):
        return f"{self.path}.{os.path.basename(conversation)}.state.json"

    def record(self, line):
        if self.words is not None:
            try:
                line = json.dumps({**json.loads(line), "folder": self.folder}, ensure_ascii=False)
            except (ValueError, TypeError):
                pass
        with open(self.received, "a", encoding="utf-8") as file:
            file.write(line + "\n")

    def keep(self):
        temporary = self.state_path + ".new"
        with open(temporary, "w", encoding="utf-8") as file:
            json.dump(self.state, file)
        os.replace(temporary, self.state_path)

    def write(self, line):
        print(line, flush=True)

    def emit(self, kind, value):
        """Writes one event and follows what it says about this conversation."""
        if kind == "turnEnded" and self.words is not None and not self.quiet:
            self.emit("context", {"used": 120000, "size": 258000})
        if isinstance(value, dict):
            self.follow(kind, value)
        line = json.dumps({"event": {"type": kind, "value": value}}, ensure_ascii=False)
        # Timestamp the actual end event. Keep receipt I/O out of its path.
        timed = kind == "turnEnded" and self.words and self.words.get("timeTurns")
        at = now_ms() if timed else None
        self.write(line)
        if timed:
            self.record(json.dumps({"ended": value["turn"], "ms": int(at)}))

    def follow(self, kind, value):
        if kind == "opened":
            self.state["conversation"] = value["conversation"]
            self.keep()
        elif kind == "accepted":
            self.state["accepted"].append(value["instruction"])
            self.keep()
        elif kind == "reported" and value.get("model"):
            self.state["model"] = value["model"]
            self.keep()
        elif kind == "turnStarted":
            self.turn = value["turn"]
        elif kind == "turnEnded":
            self.turn = None
            # A command may go on after its turn; everything else of it is over.
            self.items = {
                key: (turn, what)
                for key, (turn, what) in self.items.items()
                if turn != value["turn"] or what == "command"
            }
        elif kind == "item" and value["open"]:
            self.items[value["key"]] = (value.get("turn"), value["body"]["kind"])
        elif kind == "item":
            self.items.pop(value["key"], None)
        elif kind == "closed":
            self.items.pop(value["key"], None)
        elif kind == "requestClosed":
            self.items.pop(value["request"], None)

    def next_turn(self):
        self.turns += 1
        return f"g{self.generation}-t{self.turns}"

    def substitute(self, value):
        if isinstance(value, str):
            now = {"now": now_ms()}
            for name, known in (now | self.values).items():
                value = value.replace("$" + name, known)
            return value
        if isinstance(value, list):
            return [self.substitute(item) for item in value]
        if isinstance(value, dict):
            return {key: self.substitute(item) for key, item in value.items()}
        return value

    def flood(self, size, piece):
        """Appends to the newest open item that takes text, or opens one."""
        key = next((k for k, (_, kind) in reversed(self.items.items()) if kind in TEXT_KINDS), None)
        if key is None:
            body = {"kind": "answer", "text": "", "questions": []}
            of = self.turn or f"g{self.generation}"
            self.floods[of] = count = self.floods.get(of, 0) + 1
            # A second one must not replace the closed item of the first.
            key = f"{of}-flood" if count == 1 else f"{of}-flood{count}"
            item = {"key": key, "open": True, "body": body}
            if self.turn:
                item["turn"] = self.turn
            self.emit("item", item)
        while size > 0:
            chunk = min(size, piece)
            self.emit("append", {"key": key, "text": "x" * chunk})
            size -= chunk

    def perform(self, action):
        if "event" in action:
            event = self.substitute(action["event"])
            self.emit(event["type"], event.get("value"))
        elif "sleep" in action:
            time.sleep(action["sleep"] / 1000)
        elif "flood" in action:
            self.flood(action["flood"], action.get("piece", FLOOD_CHUNK))
        elif "waitFor" in action:
            while not os.path.exists(action["waitFor"]):
                time.sleep(0.02)
        elif "stderr" in action:
            print(action["stderr"], file=sys.stderr, flush=True)
        elif "raw" in action:
            self.write(action["raw"])
        elif "spawn" in action:
            child = subprocess.Popen(
                action["spawn"],
                stdin=subprocess.DEVNULL,
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
                start_new_session=True,
            )
            self.record(json.dumps({"spawned": child.pid}))
        elif "exit" in action:
            sys.exit(action["exit"])
        elif "hang" in action:
            signal.signal(signal.SIGTERM, signal.SIG_IGN)
            self.hanging = True

    def scripted(self, on):
        for index, entry in enumerate(self.script):
            if entry["on"] == on:
                del self.script[index]
                for action in entry["do"]:
                    self.perform(action)
                return True
        return False

    def handle(self, message):
        if "probe" in message:
            if not self.scripted("probe"):
                self.write(json.dumps({"probed": PROBED}))
        elif "open" in message:
            self.open(message["open"])
        elif "close" in message:
            if not self.scripted("close") and not self.hanging:
                sys.exit(0)
        elif "command" in message:
            command = message["command"]
            self.take(command)
            if not self.scripted(command["type"]):
                getattr(self, "on_" + command["type"])(command)

    def take(self, command):
        """Remembers what `$id`, `$turn`, `$request` and `$text` stand for."""
        content = command.get("content", {})
        text = content.get("text")
        if content.get("type") == "command":
            text = f"/{content['name']} {content['args']}".rstrip()
        turn = command.get("turn")
        if command["type"] == "instruct":
            turn = self.next_turn()
            model = command.get("settings", {}).get("model")
            # With words a refused model is not kept, and a change has to be told.
            if model and self.words is None:
                self.state["model"] = model
                self.keep()
        received = {"id": command.get("id"), "turn": turn, "request": command.get("request"), "text": text}
        self.values = {name: value for name, value in received.items() if value is not None}

    def open(self, asked):
        self.generation = asked["generation"]
        conversation = asked.get("conversation")
        chosen = asked.get("settings", {})
        if self.words is not None:
            self.folder = asked.get("folder") or self.folder
            wanted = conversation["id"] if conversation else asked["fresh"]
            self.load(self.state_of(wanted), wanted)
        self.take_delegate(asked.get("delegate"))
        reported = asked.get("reported", {}).get("model")
        known = conversation is None or conversation["id"] == self.state["conversation"]
        replaced = conversation is not None and not known
        if replaced and conversation["used"]:
            # What is kept stays: this opening changes nothing.
            self.values = {"id": conversation["id"]}
            if not self.scripted("open"):
                self.write(json.dumps({"event": {"type": "openFailed", "value": {"type": "gone"}}}))
            return
        if conversation is None or replaced:
            identifier = asked["fresh"]
            self.state = {"conversation": identifier, "accepted": [], "model": None}
            if self.words is not None:
                self.state_path = self.state_of(identifier)
        else:
            identifier = conversation["id"]
        self.hold(identifier)
        self.values = {"id": identifier}
        if self.scripted("open"):
            return
        kept = self.state["model"]
        if not replaced and conversation and not chosen.get("model") and reported and reported != kept:
            self.emit("openFailed", {"type": "otherSettings"})
            return
        opened = {"conversation": identifier, "version": "1.0.0", "replaced": replaced}
        # A child can receive its first instruction as soon as Opened is committed.
        # Unlike an adapter step, two lines may be committed separately.
        child = self.words is not None and self.words.get("child")
        if not child:
            self.emit("opened", opened)
        usual = "synthetic" if self.words is None else self.usual_model()
        settings = {"model": chosen.get("model") or kept or usual}
        if chosen.get("effort"):
            settings["effort"] = chosen["effort"]
        permission = chosen.get("permission") or (None if self.words is None else "narrow")
        if permission:
            settings["permission"] = {"value": permission, "detail": permission}
        self.emit("reported", settings)
        if child:
            self.emit("opened", opened)
        if self.words is not None:
            self.now = {"model": settings["model"], "effort": settings.get("effort"), "permission": permission}
            if "commands" in self.words:
                self.emit("commands", self.words["commands"])
            self.emit("models", self.models())
        accepted = set(self.state["accepted"])
        for instruction in asked.get("unsettled", []):
            if instruction in accepted:
                self.write(json.dumps({"event": {"type": "accepted", "value": {"instruction": instruction}}}))

    def turn_of(self, turn, text):
        self.emit("turnStarted", {"turn": turn, "by": "user", "quiet": False})
        body = {"kind": "answer", "text": f"echo: {text}", "questions": []}
        self.emit("item", {"key": f"{turn}-answer", "turn": turn, "open": False, "body": body})
        self.emit("turnEnded", {"turn": turn, "end": {"type": "completed"}})

    def on_instruct(self, command):
        if self.words is None:
            self.emit("accepted", {"instruction": command["id"]})
            self.turn_of(self.values["turn"], self.values.get("text", ""))
            return
        asked = command.get("settings", {})
        if asked.get("model") == "refused":
            self.emit("refused", {"instruction": command["id"], "message": "이 모델을 쓸 수 없습니다"})
            return
        # Without a model it goes back to the default of the list.
        wanted = {**asked, "model": asked.get("model") or self.usual_model()}
        changed = {key: value for key, value in wanted.items() if value and value != self.now.get(key)}
        if changed:
            self.now.update(changed)
            if "permission" in changed:
                changed["permission"] = {"value": changed["permission"], "detail": changed["permission"]}
            self.emit("reported", changed)
        turn, text = self.values["turn"], self.values.get("text", "")
        self.emit("accepted", {"instruction": command["id"]})
        self.word(turn, text)

    def on_steer(self, command):
        self.emit("accepted", {"instruction": command["id"]})
        if self.stream and self.turn:
            self.emit("append", {"key": self.stream, "text": self.values.get("text", "")})
        # One that arrives after the turn gets its own.
        if self.turn is None:
            self.turn_of(self.next_turn(), self.values.get("text", ""))

    def on_answer(self, command):
        if self.words is not None:
            self.answers[command["request"]] = command["answer"]
        self.emit("requestClosed", {"request": command["request"]})

    def on_interrupt(self, command):
        turn = command["turn"]
        # One that crosses the end of its turn does nothing.
        if turn != self.turn:
            return
        for key, (of, kind) in list(self.items.items()):
            if of != turn:
                continue
            if kind == "request":
                self.emit("requestClosed", {"request": key})
            else:
                self.emit("closed", {"key": key, "status": "stopped"})
        self.emit("turnEnded", {"turn": turn, "end": {"type": "interrupted"}})

    def on_set(self, command):
        key = command["key"]
        value = command.get("value")
        if self.words is not None:
            if key == "effort" and value == "refused":
                self.emit("settingRefused", {"key": key, "message": "이 추론 수준을 쓸 수 없습니다"})
                return
            usual = {"model": self.usual_model(), "permission": "narrow"}
            value = value or usual.get(key)
            self.now[key] = value or "medium"
        if key == "permission":
            permission = {"detail": value or "default"}
            if value:
                permission["value"] = value
            self.emit("reported", {"permission": permission})
        else:
            default = "synthetic" if key == "model" else "medium"
            self.emit("reported", {key: value or default})

    def on_compact(self, _command):
        turn = self.next_turn()
        self.quiet = self.words is not None
        self.emit("turnStarted", {"turn": turn, "by": "user", "quiet": True})
        if self.words is not None:
            if not self.compaction(turn):
                self.quiet = False
                return
            self.emit("context", {})
        self.emit("turnEnded", {"turn": turn, "end": {"type": "completed"}})
        self.quiet = False

    def on_endWork(self, command):
        stay = self.stays.pop(command.get("work"), None)
        if stay:
            self.kill(stay["child"])
            self.stayed(stay, "failed")
        if self.words is None:
            self.emit("work", [])
        else:
            self.tell_work()

    def run(self):
        words = self.arguments
        asked = words[words.index("--folder") + 1] if "--folder" in words else None
        started = {
            "argv": [sys.argv[1], *self.arguments],
            "folder": os.getcwd(),
            "asked": asked,
            "settings": os.environ.get("SYNTHETIC_SETTINGS"),
        }
        self.record(json.dumps(started))
        if sys.stdin.isatty():
            self.is_typed()
        for option in ("--resume", "--session-id"):
            if option in words:
                self.hold(words[words.index(option) + 1])
        if self.words is not None:
            self.serve_words()
        for line in [] if self.words is not None else sys.stdin:
            line = line.rstrip("\n")
            if self.is_typed(line):
                self.answer_typed(line)
                continue
            self.record(line)
            try:
                message = json.loads(line)
            except ValueError:
                continue
            self.handle(message)
        # Closed before its first line.
        self.is_typed()
        while self.hanging:
            time.sleep(60)


if __name__ == "__main__":
    Tool(sys.argv[1], sys.argv[2:]).run()
