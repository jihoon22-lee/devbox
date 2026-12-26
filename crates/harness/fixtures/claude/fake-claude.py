#!/usr/bin/env python3
"""A scripted Claude Code 2.1.357 for tests: `claude -p` over stream-json, without a model.

    fake-claude.py -p --input-format stream-json ... (--session-id=ID | --resume=ID)
    fake-claude.py [OPTIONS] --resume ID     the program of the user: it answers every line once
    fake-claude.py --version

$CLAUDE_CONFIG_DIR (or ~/.claude) holds fake.json, read at the start, which changes what happens, and
fake-received.jsonl, which gets how the fake was started and every line it received.
The text of an instruction says what the "model" does (see WORDS); any other text is answered with itself.
With `"words": true` in fake.json the words are those of the screen tests (see fake_words.py).
`past` in fake.json are {"id", "folder", "title", "items"} each: conversations that --resume finds in their folder,
with {"user"} and {"answer"} items. A process that opens a conversation another one has open leaves a line in
overlap.log.
"""

import json
import os
import re
import signal
import sys
import threading
import time
from subprocess import TimeoutExpired

sys.dont_write_bytecode = True  # the folder is a part of the repository
sys.path.append(os.path.dirname(os.path.abspath(__file__)))  # also under `-I`
from fake_model import BY_USER, Model, Turn, kill, new_id, now  # noqa: E402
from fake_words import Kept, Words, pictures  # noqa: E402
import asker  # noqa: E402  (its folder is on the path by now)

VERSION = "2.1.357"
MODES = ("acceptEdits", "auto", "bypassPermissions", "default", "dontAsk", "plan")
CUT_OFF = "Exit code 137\n\n\nThis command was cut off: it was killed while Claude Code was shutting down."


def options(arguments):
    """`--name=value` and `--name value`; the last one wins. An option without a value is True."""
    found, name = {}, None
    for word in arguments:
        if word.startswith("-"):
            name, equals, value = word.partition("=")
            found[name] = value if equals else True
            name = None if equals else name
        elif name:
            found[name], name = word, None
    return found


def servers_of(arguments):
    """The servers of every `--mcp-config`, which add up: each is JSON or a file with it."""
    found = {}
    for number, word in enumerate(arguments):
        name, equals, value = word.partition("=")
        if name != "--mcp-config":
            continue
        value = value if equals else "".join(arguments[number + 1:number + 2])
        try:
            if not value.startswith("{"):
                with open(value, encoding="utf-8") as file:
                    value = file.read()
            config = json.loads(value)
            if not isinstance(config, dict) or not isinstance(config.get("mcpServers", {}), dict):
                raise ValueError
            found.update(config.get("mcpServers", {}))
        except OSError:
            print("--mcp-config: cannot read file", file=sys.stderr)
        except ValueError:
            print("--mcp-config: invalid configuration", file=sys.stderr)
    return found


class Fake(Kept, Model):
    """One lock for everything: what answers a control message comes out before the turn goes on."""

    def __init__(self, home, given):
        self.home, self.given = home, given
        self.changed = threading.Condition(threading.RLock())
        path = os.path.join(home, "fake.json")
        self.script = json.load(open(path, encoding="utf-8")) if os.path.exists(path) else {}
        self.version = self.script.get("version", VERSION)
        self.session = given.get("--resume") or given.get("--session-id") or new_id()
        self.model, self.effort = given.get("--model") or "default", given.get("--effort") or "medium"
        self.bypass = "--dangerously-skip-permissions" in given
        self.mode = "bypassPermissions" if self.bypass else given.get("--permission-mode") or "default"
        self.before_plan = "default" if self.mode == "plan" else self.mode  # what an approved plan goes back to
        self.auto_in_plan = True  # until useAutoModeDuringPlan is set to false
        self.queue, self.ended, self.requests, self.rules, self.tasks = [], [], {}, [], {}
        self.processes = []  # every command that was started
        self.asker = asker.Injected("socket")
        self.turn, self.running = None, None  # running: the command in the foreground and its call
        self.eof = self.failed = self.greeted = False
        self.results = self.output = self.told_output = 0
        folder = re.sub(r"[^A-Za-z0-9]", "-", os.getcwd())
        self.history = os.path.join(home, "projects", folder, f"{self.session}.jsonl")

    # The pipe

    def log(self, **entry):
        line = json.dumps({"pid": os.getpid(), **entry}, ensure_ascii=False) + "\n"
        with open(os.path.join(self.home, "fake-received.jsonl"), "ab", 0) as file:
            file.write(line.encode())

    def write(self, message):
        with self.changed:
            try:
                print(json.dumps(message, ensure_ascii=False), flush=True)
            except OSError:  # nobody reads
                self.give_up()

    def give_up(self):
        """Ends now, with 1, and leaves no command behind."""
        for process in self.processes:
            if process.poll() is None:
                kill(process)
        asker.stop_shells()
        os._exit(1)

    def say(self, kind, **fields):
        message = {"type": kind, **fields, "uuid": new_id(), "session_id": self.session}
        if kind in ("user", "assistant"):
            message["timestamp"] = now()
        elif kind != "stream_event":
            message["written_at"] = now()
        self.write(message)
        return message["uuid"]

    def system(self, subtype, **fields):
        self.say("system", subtype=subtype, **fields)

    def lifecycle(self, instruction, state, **more):
        self.say("command_lifecycle", command_uuid=instruction, state=state, **more)

    def receive(self, line):
        try:
            message = json.loads(line)
        except ValueError as error:
            print(f"Error parsing streaming input line (type=unknown, {len(line)} chars): {error}", file=sys.stderr)
            self.give_up()
        self.log(line=message)
        kind = message.get("type")
        if kind == "control_request":
            self.control(message["request_id"], message["request"])
        elif kind == "control_response":
            self.answered(message["response"])
        elif kind == "user":
            content = message["message"]["content"]
            text = "\n".join(part.get("text", "") for part in content if part["type"] != "image")
            given = {"uuid": message["uuid"], "text": text, "pictures": pictures(content)}
            with self.changed:
                self.lifecycle(message["uuid"], "queued")
                self.queue.append({**given, "later": message.get("priority") == "later"})
                self.changed.notify_all()

    # Control messages: a handler gives the fields of the answer, and may leave lines for after it

    def control(self, request, asked):
        subtype = str(asked.get("subtype", "undefined"))
        time.sleep(self.script.get("delays", {}).get(subtype, 0) / 1000)
        with self.changed:
            self.after = lambda: None
            handler = getattr(self, f"on_{subtype}", None)
            if subtype in self.script.get("errors", {}):
                response = {"subtype": "error", "error": self.script["errors"][subtype]}
            elif handler:
                response = {"subtype": "success", **handler(asked)}
            else:
                response = {"subtype": "error", "error": f"Unsupported control request subtype: {subtype}"}
            self.write({"type": "control_response", "response": {**response, "request_id": request}})
            self.after()

    def on_initialize(self, _):
        account = {"tokenSource": "none", "apiProvider": "firstParty"}
        if self.script.get("signedIn", True):
            account["apiKeySource"] = "ANTHROPIC_API_KEY"
        busy = "running" if self.turn or self.agents() else "idle"
        answer = {
            "commands": [
                {"name": name, "description": f"{name} it", "argumentHint": "", "builtin": True}
                for name in ("compact", "review", "clear")
            ],
            "models": [
                {"value": value, "resolvedModel": resolved, "displayName": value, "description": value,
                 "supportsEffort": True, "supportedEffortLevels": ["low", "medium", "high"]}
                for value, resolved in self.models().items()
            ],
            "account": account,
            "pid": os.getpid(),
            "claude_code_version": self.version,
            "current_permission_mode": self.mode,
            "session_state": "requires_action" if self.requests else busy,
            "work_in_flight": {"background_tasks": len(self.tasks), "session_crons": 0, "session_cron_list": [],
                               "busy": busy == "running"},
        }
        if self.greeted:
            self.after = self.tell_tasks
        self.greeted = True
        waiting = [entry["message"] for entry in self.requests.values()]
        return {"response": answer, "pending_permission_requests": waiting, "pending_user_dialog_requests": []}

    def on_get_settings(self, _):
        applied = {"model": self.resolved(), "effort": self.effort}
        # `effective` is what the files say, not what was set since (`e49_tool_default`).
        return {"response": {"effective": {}, "sources": self.script.get("sources", []), "applied": applied}}

    def on_apply_flag_settings(self, asked):
        self.effort = asked["settings"].get("effortLevel", self.effort) or "medium"
        self.auto_in_plan = asked["settings"].get("useAutoModeDuringPlan", self.auto_in_plan)
        return {}

    def on_set_model(self, asked):
        self.model = asked["model"]
        self.say_user(f"<local-command-stdout>Set model to `{self.model}`</local-command-stdout>", isReplay=True,
                      local_command_run={"command": "model", "args": self.model})
        return {"response": {"model": self.resolved()}}

    def on_set_permission_mode(self, asked):
        mode = asked["mode"]
        if mode not in MODES:
            words = f"Cannot set permission mode: must be one of {', '.join(MODES)}"
            return {"subtype": "error", "error": words, "error_code": "invalid_mode"}
        if mode == "bypassPermissions" and not self.bypass:
            words = "Cannot set permission mode to bypassPermissions because the session was not launched with it"
            return {"subtype": "error", "error": words, "error_code": "bypass_not_launched"}
        self.mode, self.after = mode, self.tell_mode
        if mode != "plan":
            self.before_plan = mode
        return {"response": {"mode": mode}}

    def on_get_context_usage(self, _):
        return {"response": {"totalTokens": 17000 + self.output, "maxTokens": 400000}}

    def on_interrupt(self, asked):
        answer = {"still_queued": [given["uuid"] for given in self.queue]}
        if asked.get("cancel_queued"):
            answer = {"still_queued": [], "cancelled": answer["still_queued"]}
            for given in self.queue:
                self.lifecycle(given["uuid"], "cancelled")
            self.queue.clear()
        for request in list(self.requests):
            self.write({"type": "control_cancel_request", "request_id": request})
            del self.requests[request]
        for task in self.agents():  # a command in the background goes on
            self.end_task(task, "killed")
        if self.turn:
            self.turn.stopped = True
            if self.running:
                kill(self.running[0])
        self.changed.notify_all()
        return {"response": answer}

    def on_stop_task(self, asked):
        self.end_task(asked["task_id"], "killed")
        return {"response": {}}

    def tell_mode(self):
        self.system("status", status=None, permissionMode=self.mode)

    def models(self):
        names = self.script.get("models", ["claude-opus-5-6", "sonnet"])
        resolved = {name: name if name.startswith("claude-") else f"claude-{name}-5-5" for name in names}
        return {"default": resolved[names[0]], **resolved}

    def resolved(self):
        return self.models().get(self.model, self.model)

    # Turns, one after the other

    def work(self):
        while True:
            with self.changed:
                self.changed.wait_for(lambda: self.queue or self.ended or self.eof and not self.tasks)
                if not self.queue and not self.ended:
                    return
                turn = self.turn = Turn(self.queue.pop(0)) if self.queue else Turn(run=self.ended.pop(0))
            self.take(turn)
            with self.changed:
                self.turn = None
                if turn.given and self.failed:
                    self.lifecycle(turn.ids[0], "cancelled", idle=True)
                elif turn.given:
                    self.lifecycle(turn.ids[0], "completed")

    # The end

    def close_server(self):
        if self.asker.server:
            process = self.asker.server.process
            self.asker.close()
            try:
                process.wait(timeout=2)
            except TimeoutExpired:
                process.kill()
                process.wait()

    def on_term(self, *_):
        self.close_server()
        asker.stop_shells()
        self.log(end="SIGTERM")
        with self.changed:
            for entry in self.tasks.values():
                if entry["process"]:
                    kill(entry["process"])
            if self.running:
                kill(self.running[0])
                self.done(self.running[1], CUT_OFF, permission_decision=BY_USER)
            os._exit(143)

    def serve(self):
        """What goes to the standard error output, if anything."""
        there = self.begin()
        if "--resume" in self.given and not there:
            words = f"No conversation found with session ID: {self.session}"
            self.say("result", subtype="error_during_execution", is_error=True, num_turns=0, errors=[words],
                     startup_failure_reason="resume_target_not_found", result_index=0)
            return words
        if "--resume" not in self.given and there:
            return f"Error: Session ID {self.session} is already in use."
        self.hold()
        servers = servers_of(sys.argv[1:])
        self.delegate = next((name for name in servers if name.startswith(asker.OURS)), None)
        self.asker.take(servers)
        worker = threading.Thread(target=self.work, daemon=True)
        worker.start()
        for line in sys.stdin.buffer:
            self.receive(line.decode("utf-8", "replace").strip())
        asker.stop_shells()
        self.log(end="eof")
        with self.changed:
            self.eof = True
            self.changed.notify_all()
        while worker.is_alive():  # with a limit: only then a signal is handled
            worker.join(0.05)
        self.close_server()


class Scripted(Words, Fake):
    """With the words of the screen tests, when fake.json says so."""


def run():
    given = options(sys.argv[1:])
    fake = Scripted(os.environ.get("CLAUDE_CONFIG_DIR") or os.path.expanduser("~/.claude"), given)
    if "--version" in given:
        print(f"{fake.version} (Claude Code)", flush=True)
        return 0
    fake.log(start={"args": sys.argv[1:], "cwd": os.getcwd(), "env": sorted(os.environ)})
    signal.signal(signal.SIGTERM, fake.on_term)
    words = fake.script.get("startError")
    if "-p" not in given and isinstance(given.get("--resume"), str):
        words = words or fake.terminal()
    elif "-p" not in given or any(given.get(f"--{way}-format") != "stream-json" for way in ("input", "output")):
        words = "Error: the fake only speaks -p with stream-json"
    else:
        words = words or fake.serve()
    if words:
        print(words, file=sys.stderr, flush=True)
    return 1 if words or fake.failed else 0


if __name__ == "__main__":
    os._exit(run())
