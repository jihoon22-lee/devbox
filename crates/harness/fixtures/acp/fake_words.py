"""The words of the screen tests, which every fake tool knows (see `../codex/codex_words.py`), in the lines of
fake-acp.py. Used with `"words": true` in fake.json; the words of fake_turns.py are others.

    run: <command>, patch: <file>, edit: <file>, images, ask, slow: <seconds>, fail: <text>, compact,
    many: <n>, stay: <seconds>, say: <file>

`edit` adds a line without asking, `images` tells of the pictures of the instruction. Anything else is only answered.
A turn that was not stopped, refused or failed ends with the answer `echo: <instruction>`.
`commands` in fake.json are {"name", "description"} each and stand for the tool's own.
What is not as with the other fakes is so with these two tools: a refusal ends the turn; a question has something to
pick, so `ask` asks one; what is sent into an answer is answered behind it, in the same turn; `stay` is a subagent of
OpenCode and a schedule of Antigravity, not a process; Antigravity does not tell that it compacts by itself; the model
`refused` is refused when it is set and not when an instruction names it.

`Record` is there without the words: the list and the reading of old conversations, one process at a time on each, and
the terminal.
"""

import base64
import fcntl
import hashlib
import json
import os
import sys
import time
from types import SimpleNamespace

from fake_talk import Failed, Stopped, new_id, now, words
from fake_turns import AntigravityTalk, OpenCodeTalk

sys.path.append(os.path.dirname(os.path.dirname(os.path.realpath(__file__))))
import asker  # noqa: E402

SAY_CHUNK = 64 * 1024  # what `say:` sends at once
REFUSED = "이 모델을 쓸 수 없습니다"


def pieces(text, size):
    """`text` in parts of at most `size` bytes, none of which splits a character."""
    data = text.encode()
    start = 0
    while start < len(data):
        end = min(start + size, len(data))
        while end < len(data) and data[end] & 0xC0 == 0x80:
            end -= 1
        yield data[start:end].decode()
        start = end


def filled(text):
    return text.replace("$now", str(time.time_ns() // 1_000_000))


class Words:
    """Goes before a talk of fake_turns.py."""

    SIZE = 258000
    pictures = ()  # of the last instruction, in base64

    def size(self):
        return self.SIZE

    def full(self):
        return 120000

    def go_on(self, text):
        """After a tool: the echo says it."""

    def play(self, text):
        if text == "/compact":  # not a word: Devbox compacts with it
            return super().play(text)
        verb, colon, rest = text.partition(": ")
        if verb in asker.WORDS and (colon or text == "tools"):
            return self.asked_word(verb, rest)
        if colon or text in ("ask", "compact", "images"):
            word = getattr(self, f"word_{verb}", None)
            if word:
                word(rest)
        self.say(f"echo: {text}")

    def asked_word(self, verb, rest):
        """A word of `asker.py`: its answer is the answer of the turn."""
        call = None
        if verb == "call" and self.server_name:
            name, _, arguments = rest.partition(" ")
            if name in ("list_targets", "start_child", "child_status", "send_child", "stop_child"):
                call = self.delegation(name, json.loads(arguments or "{}"))
        work = asker.Work(self.asker, verb, rest, self.folder, **self.SHELL)
        try:
            while not work.done.is_set():
                self.pause(0.02)
        except Stopped:
            work.cancel()
            raise
        if call:
            self.delegation_done(call, work.text)
        self.say(work.text)

    def word_run(self, command):
        self.shell(filled(command))

    def word_images(self, _):
        data = [base64.b64decode(picture) for picture in self.pictures]
        told = [f"그림 {number}: {len(one)} {hashlib.sha256(one).hexdigest()[:12]}" for number, one in enumerate(data, 1)]
        self.say("\n".join(told) or "그림 없음")

    def word_patch(self, name):
        self.one_more(os.path.basename(name), "patched", True)

    def word_edit(self, name):
        self.one_more(name, "edited", False)

    def one_more(self, name, line, asks):
        """A file with one more line at its end."""
        path, old = self.place(name)
        more = f"{line}\n" if not old or old.endswith("\n") else f"\n{line}\n"
        # An edit names what it replaces: here the last line.
        last = old.splitlines(keepends=True)[-1] if old else None
        self.change(path, old, (old or "") + more, last and (last, last + more), asks)

    def word_ask(self, _):
        self.on_ask()

    def word_slow(self, seconds):
        self.say(*["느림 "] * round(float(seconds) / 0.2), "", pause=0.2)

    def word_compact(self, _):
        """The tool makes room by itself, in the middle of a turn."""
        self.on_compact()

    def word_many(self, count):
        for number in range(1, int(count) + 1):
            said = f"행 {number}"
            if number % 2:
                self.short(f"echo {said}", said)
            else:
                self.say(said)

    def word_stay(self, seconds):
        self.on_stay(seconds)

    def word_say(self, name):
        said = json.loads(self.place(name)[1])
        self.message()
        for piece in pieces(filled(said["head"]), SAY_CHUNK):
            self.pause(0)
            self.chunk(piece)
        for piece in said["tail"]:
            self.pause(said["every"] / 1000)
            self.chunk(filled(piece))
        self.counted()


class OpenCodeWords(Words, OpenCodeTalk):
    SERVER = "child"

    def delegation(self, name, arguments):
        tool = f"{self.server_name}_{name}"
        call = self.tool(tool, "other", tool, arguments)
        self.permit(tool, "*", tool, call)
        return call

    def delegation_done(self, call, text):
        self.done(call, {"truncated": False}, text)

    SHELL = {"apart": True}
    QUESTION = ("색", "어느 색입니까?", {"빨강": "", "파랑": ""})

    def change(self, path, old, new, piece, asks):
        name = os.path.relpath(path, self.folder)
        if piece:
            tool, given = "edit", {"path": name, "oldString": piece[0], "newString": piece[1]}
            said = f"Edited {name} (1 replacement)"
        else:
            tool, given = "write", {"path": name, "content": new}
            said = f"Created file successfully: {name}"
        call = self.tool(tool, "edit", tool, given, [path])
        diff = {"type": "diff", "path": path, "oldText": old, "newText": new}
        if asks:
            self.permit("edit", name, tool, call, title=name, content=[diff])
        with open(path, "w", encoding="utf-8") as file:
            file.write(new)
        self.done(call, {"truncated": False}, said)

    def short(self, command, printed):
        """A command that asks nothing and is over at once."""
        given = {"command": command, "cwd": self.folder}
        call = self.tool("shell", "execute", command, given, [self.folder], {"cwd": self.folder})
        self.done(call, {"status": "completed", "truncated": False, "exit": 0}, printed)

    def word_fail(self, text):
        raise Failed(-32603, f"Internal error: {text}", {"service": "session", "errorName": "provider.other"})


class AntigravityWords(Words, AntigravityTalk):
    SERVER = "worker"
    SHELL = {"terminal": True}
    QUESTION = ("색", ["빨강", "파랑"])

    def delegation(self, name, arguments):
        given = {"ServerName": self.server_name, "ToolName": name, "Arguments": arguments}
        call = self.tool("call_mcp_tool", "execute", f"MCP Tool {name}", given, status="pending")
        self.permit(call)
        return call

    def delegation_done(self, call, text):
        self.update("tool_call_update", **call, status="completed", content=words(text))

    def change(self, path, old, new, piece, asks):
        if piece:
            tool, given = "edit_file", {"Path": path, "Replacement": piece[1], "Target": piece[0]}
            asked = {"type": "diff", "path": path, "newText": piece[1], "oldText": piece[0]}
        else:
            tool, given = "write_file", {"Path": path, "Content": new, "Overwrite": old is not None}
            asked = {"type": "diff", "path": path, "newText": new}
        call = self.tool(tool, "edit", f"File {os.path.basename(path)}", given, [path])
        if asks and self.fake.folder.conversations()[self.id]["mode"] != "accept-edits":
            self.permit(call, content=[asked])
        with open(path, "w", encoding="utf-8") as file:
            file.write(new)
        diff = {"type": "diff", "path": path, "newText": new, **({} if old is None else {"oldText": old})}
        self.update("tool_call_update", **{**call, "status": "completed"}, rawOutput={}, content=[diff])

    def short(self, command, printed):
        given = {"CommandLine": command, "WaitMsBeforeAsync": 10000, "toolSummary": "fake"}
        call = self.tool("run_command", "execute", command, given)
        over = SimpleNamespace(code=0, printed=lambda: printed)
        self.update("tool_call_update", **{**call, **self.ran(over)})

    def word_fail(self, text):
        self.message()
        self.chunk(f"\n⚠ agent executor error: generating and executing: {text}\n")
        raise Failed


class Record:
    """Goes before `Fake`: what a tool does with the conversations that are not open in it. `past` in fake.json are
    {"id", "folder", "title", "items"} each, the newest first, and an item of these is {"user"}, {"answer"} or
    {"command", "output", "code"}. They are in the list, and in conversations.json once something is added to them."""

    PAGE = None  # how many a list gives at once

    def __init__(self, folder, skips):
        super().__init__(folder, skips)
        self.held = {}  # the lock of each conversation that is written here
        past = enumerate(self.script.get("past", []), 1)
        folder.past = {talk["id"]: self.recalled(talk, 60 * age) for age, talk in past}

    def recalled(self, talk, age):
        turns = []
        for number, item in enumerate(talk["items"], 1):
            if "user" in item or not turns:
                turns.append({"state": "done", "items": []})
            if "answer" in item:
                item = {**item, "of": f"past-{number}"}
            elif "command" in item:
                item = {"call": {"toolCallId": f"past-{number}", "kind": "execute", "title": item["command"],
                                 "status": "completed", **self.command(talk["folder"], **item)}}
            turns[-1]["items"].append(item)
        texts = [item["user"] for item in talk["items"] if "user" in item]
        written = now(os.path.getmtime(os.path.join(self.folder.path, "fake.json")) - age)
        return {**self.START, "cwd": talk["folder"], "title": talk["title"], "texts": texts, "turns": turns,
                "updatedAt": written}

    def receive(self, request, method, params):
        self.offered = params.get("mcpServers", [])  # what this way of opening gives
        super().receive(request, method, params)

    def open(self, conversation, reading=False):
        if not reading:
            self.hold(conversation)
        before = getattr(self.talks.get(conversation), "asker", None)
        super().open(conversation)
        if before:
            before.close()
        talk = self.talks[conversation]
        if not hasattr(talk, "SERVER"):  # without the words nothing uses them
            return
        talk.asker = asker.Injected(talk.SERVER)
        given = {one["name"]: {**one, "env": {each["name"]: each["value"] for each in one.get("env", [])}}
                 for one in self.offered if "command" in one}
        talk.server_name = next((name for name in given if name.startswith(asker.OURS)), None)
        talk.asker.take(given, cwd=talk.folder)

    def hold(self, conversation):
        """Keeps the conversation while this process has it. One that another process has is opened all the same, as
        both tools do, and `overlap.log` says so."""
        if conversation in self.held:
            return
        place = os.path.join(self.folder.path, "held")
        os.makedirs(place, exist_ok=True)
        lock = self.held[conversation] = open(os.path.join(place, conversation), "w")
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            with open(os.path.join(self.folder.path, "overlap.log"), "a", encoding="utf-8") as file:
                file.write(json.dumps({"id": conversation, "argv": sys.argv}) + "\n")

    def release(self, conversation):
        """One that was only read is not held."""
        lock = self.held.pop(conversation, None)
        if lock:
            lock.close()

    def result(self, request, result):
        """A turn is over in the record before its reply is out: what is read next has its end."""
        self.settle(request, "stopped" if result.get("stopReason") == "cancelled" else "done")
        super().result(request, result)

    def error(self, request, *said):
        self.settle(request, "failed")
        super().error(request, *said)

    def settle(self, request, state):
        for talk in self.talks.values():
            if talk.run and talk.run.prompt is not None and talk.run.prompt == request:
                talk.over(state)

    def on_session_prompt(self, request, params):
        """What was only read is written from here on."""
        talk = self.talk(params)
        self.hold(talk.id)
        talk.pictures = [part["data"] for part in params["prompt"] if part.get("type") == "image"]
        super().on_session_prompt(request, params)

    def on_session_list(self, request, params):
        kept = [(id, one) for id, one in self.folder.conversations().items()
                if params.get("cwd") in (None, one["cwd"])]
        # Within a second the last one made is the newest.
        kept = sorted(reversed(kept), key=lambda one: one[1]["updatedAt"], reverse=True)
        at = int(params.get("cursor") or 0)
        kept = kept[at:at + self.PAGE] if self.PAGE else kept
        # As recorded: there is a next page behind every one that has something.
        more = {"nextCursor": str(at + len(kept))} if self.PAGE and kept else {}
        listed = [{"sessionId": id, **{name: one[name] for name in ("cwd", "title", "updatedAt")}} for id, one in kept]
        self.result(request, {"sessions": listed, **more})

    def on_session_load(self, request, params):
        """Tells all of a conversation again and opens it. Nothing is written yet, so nothing is held."""
        id = params["sessionId"]
        self.look_up(params)
        self.open(id, reading=True)
        for turn in self.folder.conversations()[id].get("turns", []):
            for item in turn["items"]:
                self.again(id, item)
        self.loaded(request, id)

    def terminal(self, id):
        """The program of the user: every line is answered once, until `exit` or the end of the input."""
        if id not in self.folder.conversations():
            print(f"Session not found: {id}", file=sys.stderr)
            return 1
        self.hold(id)
        for line in sys.stdin:
            line = line.rstrip("\n")
            self.folder.received({"typed": line})
            if line == "exit":
                break
            turn = {"state": "done", "items": [{"user": line}, {"answer": f"echo: {line}", "of": new_id("msg")}]}

            def add(kept):
                kept.update(texts=[*kept["texts"], line], turns=[*kept.get("turns", []), turn])

            self.folder.keep(id, add)
            print(f"echo: {line}", flush=True)
        return 0


class OpenCodeRecord(Record):
    PAGE = 100

    def command(self, folder, command, output="", code=0):
        metadata = {"status": "completed", "truncated": False, "exit": code}
        return {"name": "shell", "locations": [{"path": folder}], "rawInput": {"command": command, "cwd": folder},
                "content": words(output or f"(no output, exit code {code})"), "rawOutput": {"metadata": metadata}}

    def again(self, id, item):
        """A call that goes on is told as it is by now."""
        if "call" not in item:
            kind, of = ("user", new_id("msg")) if "user" in item else ("agent", item["of"])
            text = {"type": "text", "text": item.get("user") or item.get("answer")}
            self.update(id, f"{kind}_message_chunk", {"messageId": of, "content": text})
            return
        call = item["call"]
        names = ("toolCallId", "name", "title", "kind", "locations", "rawInput")
        self.update(id, "tool_call", {**{name: call[name] for name in names}, "status": "pending"})
        more = ("kind", "title", "rawInput") if call["status"] == "in_progress" else ("content", "rawOutput")
        names = ("toolCallId", "status", "locations", *more)
        self.update(id, "tool_call_update", {name: call[name] for name in names})

    def loaded(self, request, id):
        self.greet(request, id, {})


class AntigravityRecord(Record):
    def command(self, folder, command, output="", code=0):
        given = {"CommandLine": command, "WaitMsBeforeAsync": 10000, "toolSummary": "fake"}
        over = SimpleNamespace(code=code, printed=lambda: output)
        return {"name": "run_command", "args": given, "rawInput": given, **AntigravityTalk.ran(None, over)}

    def on_session_load(self, request, params):
        """Not only read: a turn that runs in another process is written down as stopped. What that one writes next
        puts it back."""
        id = params["sessionId"]
        turns = self.folder.conversations().get(id, {}).get("turns", [])
        running = [turn for turn in turns if turn["state"] == "running"]
        if running and id not in self.talks:
            for turn in running:
                turn["state"] = "stopped"
                for call in (item["call"] for item in turn["items"] if "call" in item):
                    if call["status"] in ("pending", "in_progress"):
                        call.update(status="failed", rawOutput={"output": ""}, content=words(""))
            self.folder.keep(id, turns=turns)
        super().on_session_load(request, params)

    def again(self, id, item):
        if "call" in item:
            self.update(id, "tool_call", item["call"])
        elif "user" in item:
            self.update(id, "user_message_chunk", {"content": {"type": "text", "text": item["user"]}})
        else:
            text = {"type": "text", "text": item["answer"]}
            self.update(id, "agent_message_chunk", {"content": text, "messageId": item["of"]})

    def loaded(self, request, id):
        self.greet(request, id, {"sessionId": id})
        self.update(id, "usage_update", {"used": 0, "size": self.Talk.SIZE})
        self.update(id, "session_info_update", {"title": self.folder.conversations()[id]["title"]})


class Screen:
    """Goes before a tool of fake-acp.py: what the tool says of itself."""

    def __init__(self, folder, skips):
        super().__init__(folder, skips)
        given = self.script.get("commands")
        if given is not None:
            # OpenCode's adapter offers what stands behind `compact`.
            theirs = {command["name"]: command["description"] for command in given}
            self.COMMANDS = {"compact": self.COMMANDS["compact"], **theirs}

    def on_session_set_config_option(self, request, params):
        if params["configId"] == "model" and params["value"].split("/")[-1] == "refused":
            self.error(request, -32602, REFUSED)
        else:
            super().on_session_set_config_option(request, params)


SPEAKING = {OpenCodeTalk: (OpenCodeWords, "mock/refused"), AntigravityTalk: (AntigravityWords, "refused")}


def speaking(tool):
    """The tool of fake-acp.py with the words, and with a model that is refused."""
    talk, refused = SPEAKING[tool.Talk]
    models = {**tool.MODELS, refused: ("refused", ["low", "high"])}
    return type(tool.__name__, (Screen, tool), {"Talk": talk, "MODELS": models})
