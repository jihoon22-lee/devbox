#!/usr/bin/env python3
"""A scripted `pi --mode rpc` for tests with a real process, in the shapes of the traces.

`$PI_CODING_AGENT_DIR/fake.json` is its script, every field optional:
  signedIn (bool), models ([{provider, id}]), openDialogs ([request fields]),
  delays ({command: seconds}), errors ({command: message}), version (text),
  dies (text: it says this and ends).
What it gets goes to `fake-received.jsonl` in the same folder.

The text of an instruction picks what a run does: "run: <command>", "patch: <file>", "ask",
"slow: <seconds>", "fail: <400|500>", "retry: <text that waits behind it>", "compact",
"/hello"; anything else is echoed.
With `"words": true` in fake.json the words are those of the screen tests (see fake_words.py).

`past` in fake.json are {"id", "folder", "title", "items"} each: conversations that are found by their
ID in their folder, with {"user"} and {"answer"} items. A process that opens a conversation another one
has open leaves a line in overlap.log. `pi --session-id <id>` without a mode is the program of the user:
it answers every line once, until `exit` or the end of the input.
"""

import json
import os
import queue
import signal
import subprocess
import sys
import threading
import time
import uuid

# The fixtures folder holds no compiled files.
sys.dont_write_bytecode = True
from fake_words import Aborted, Kept, Words, block, placed  # noqa: E402
import asker  # noqa: E402  (its folder is on the path by now)

VERSION = "1.10.0"
LEVELS = ["off", "minimal", "low", "medium", "high"]
BUSY = ("Agent is already processing. Specify streamingBehavior ('steer' or 'followUp') "
        "to queue the message.")


def stamp():
    return int(time.time() * 1000)


def usage():
    return {"input": 1000, "output": 40, "cacheRead": 0, "cacheWrite": 0, "totalTokens": 1040,
            "cost": {"input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0, "total": 0}}


def model_of(provider, name):
    return {"id": name, "name": name, "api": "openai-completions", "provider": provider,
            "baseUrl": "http://127.0.0.1:1/v1", "reasoning": True, "input": ["text"],
            "cost": {"input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0},
            "contextWindow": 32000, "maxTokens": 4000, "compat": {}}


# What Pi says without a sign-in.
UNKNOWN = {**model_of("unknown", "unknown"), "api": "unknown", "reasoning": False, "input": []}


class Arguments:
    def __init__(self, args):
        self.session_id = self.session = self.model = self.thinking = self.mode = None
        self.keep = True
        self.extensions, self.no_extensions = [], False
        given = iter(args)
        other = False
        for arg in given:
            if arg == "--session-id":
                self.session_id = next(given, None)
            elif arg == "--session":
                self.session = next(given, None)
            elif arg == "--model":
                self.model = next(given, None)
            elif arg == "--thinking":
                self.thinking = next(given, None)
            elif arg == "--mode":
                self.mode = next(given, None)
            elif arg in ("--continue", "--resume"):
                other = True
            elif arg in ("-e", "--extension"):
                self.extensions.append(next(given, ""))
            elif arg == "--no-extensions":
                self.no_extensions = True
            elif arg == "--no-session":
                self.keep = False
        if other and self.session_id:
            sys.stderr.write("--session-id cannot be used with --continue or --resume\n")
            sys.exit(1)


class Fake(Kept):
    def __init__(self, home, script, args):
        self.home, self.script = home, script
        # Of the output and of what the commands and the run both change.
        self.lock = threading.RLock()
        self.models = [model_of(m["provider"], m["id"]) for m in self.script.get(
            "models", [{"provider": "mock", "id": "mock-a"}, {"provider": "mock", "id": "mock-b"}])]
        self.model = None
        if not self.script.get("signedIn", True):
            self.models = []
        if self.models:
            chosen = [m for m in self.models if f'{m["provider"]}/{m["id"]}' == args.model]
            self.model = (chosen or self.models)[0]
        self.level = args.thinking if args.thinking in LEVELS else "medium"
        self.messages = []
        self.load(args)
        self.running = False
        self.compacting = False
        self.steers = []
        self.aborted = threading.Event()
        self.abort_ids = []
        self.command = None
        self.answers = {}
        self.asker = asker.Injected("socket")

    # The conversation and its file.

    def load(self, args):
        folder = os.path.join(self.home, "sessions")
        self.id = args.session_id or str(uuid.uuid4())
        self.file = args.session or os.path.join(folder, f"{self.id}.jsonl")
        if os.path.exists(self.file):
            with open(self.file, encoding="utf-8") as file:
                self.id = json.loads(file.readline())["id"]
        elif there := self.past(os.path.basename(self.file)):
            self.id, self.messages = there
        if args.keep:
            self.hold()
        if os.path.exists(self.file):  # read only now, or what another one still writes is lost
            with open(self.file, encoding="utf-8") as file:
                self.messages = [json.loads(line) for line in file][1:]
        if not args.keep:
            self.file = None

    def remember(self, message):
        self.messages.append(message)
        if self.file is None:
            return
        os.makedirs(os.path.dirname(self.file), exist_ok=True)
        # Another one may open it at any time.
        with open(self.file + ".new", "w", encoding="utf-8") as file:
            for line in [{"type": "session", "id": self.id, "cwd": os.getcwd()}, *self.messages]:
                file.write(json.dumps(line) + "\n")
        os.replace(self.file + ".new", self.file)

    # Lines.

    def send(self, line):
        with self.lock:
            sys.stdout.write(json.dumps(line) + "\n")
            sys.stdout.flush()

    def event(self, kind, **fields):
        self.send({"type": kind, **fields})

    def response(self, asked, data=None, error=None):
        line = {"id": asked.get("id"), "type": "response", "command": asked.get("type"),
                "success": error is None}
        if error is not None:
            line["error"] = error
        elif data is not None:
            line["data"] = data
        self.send(line)

    def dialog(self, method, **fields):
        to = str(uuid.uuid4())
        self.answers[to] = queue.Queue()
        self.event("extension_ui_request", id=to, method=method, **fields)
        return to

    # A run.

    def message(self, role, content, **fields):
        message = {"role": role, "content": content, **fields, "timestamp": stamp()}
        self.event("message_start", message=message)
        self.event("message_end", message=message)
        self.remember(message)

    def assistant(self, content, stop, update=None, **fields):
        head = {"role": "assistant", "content": [], "api": "openai-completions",
                "provider": "mock", "model": "mock-a", "usage": usage()}
        self.event("message_start", message={**head, "stopReason": "pending", "timestamp": stamp()})
        if update:
            # A stop changes how it ends.
            fields.update(update() or {})
        message = {**head, "content": content, "stopReason": stop, "timestamp": stamp(), **fields}
        self.event("message_end", message=message)
        self.remember(message)

    def piece(self, **event):
        self.event("message_update", usage=usage(), assistantMessageEvent=event)

    def turn_end(self, stop):
        self.event("turn_end", message={"role": "assistant", "stopReason": stop}, toolResults=[])

    def say(self, text, then=lambda: None):
        def stream():
            self.piece(type="text_start", contentIndex=0)
            self.piece(type="text_delta", contentIndex=0, delta=text)
            self.piece(type="text_end", contentIndex=0, content=text)

        self.assistant(block(text), "stop", stream)
        then()
        self.turn_end("stop")

    def tool(self, name, args, work):
        """One tool call. `work` gives its result and whether it failed."""
        call = f"call_{len(self.messages)}"

        def stream():
            self.piece(type="toolcall_start", contentIndex=0, id=call, toolName=name)
            self.piece(type="toolcall_delta", contentIndex=0, delta=json.dumps(args))
            self.piece(type="toolcall_end", contentIndex=0)

        content = [{"type": "toolCall", "id": call, "name": name, "arguments": args}]
        self.assistant(content, "toolUse", stream)
        self.event("tool_execution_start", toolCallId=call, toolName=name, args=args)
        result, failed = work(call)
        self.event("tool_execution_end", toolCallId=call, toolName=name, result=result,
                   isError=failed)
        self.message("toolResult", result["content"], toolCallId=call, toolName=name,
                     details={}, isError=failed)
        self.turn_end("toolUse")
        if self.aborted.is_set():
            raise Aborted
        for text in self.take_steers():
            self.message("user", block(text))
        self.event("turn_start")

    def shell(self, command):
        self.tool("bash", {"command": command}, self.running_of(command))

    def running_of(self, command):
        def work(call):
            with self.lock:
                if self.aborted.is_set():
                    return {"content": block("Operation aborted"), "details": {}}, True
                self.command = subprocess.Popen(
                    ["bash", "-c", command], stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                    stderr=subprocess.STDOUT, start_new_session=True)
            output = self.command.communicate()[0].decode("utf-8", "replace")
            code, self.command = self.command.returncode, None
            self.event("tool_execution_update", toolCallId=call, toolName="bash",
                       args={"command": command}, partialResult={"content": block(output)})
            if self.aborted.is_set():
                return {"content": block(f"{output}\n\nCommand aborted"), "details": {}}, True
            said = {"output": output, "truncated": False, "exit_code": code}
            return {"content": block(output), "structuredContent": said, "details": {}}, code != 0

        return work

    def kill(self):
        with self.lock:
            command = self.command
        if command:
            try:
                os.killpg(command.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass

    def patch(self, path):
        def work(_call):
            with open(path, "w", encoding="utf-8") as file:
                file.write("patched\n")
            return {"content": block(f"Successfully wrote to {path}")}, False

        self.tool("write", {"path": path, "content": "patched\n"}, work)

    def ask(self):
        to = self.dialog("confirm", title="Extension gate", message="go on?")
        answer = self.answers[to].get()
        if self.aborted.is_set():
            raise Aborted
        said = "cancelled" if answer.get("cancelled") else str(answer.get("confirmed")).lower()
        self.say(f"confirmed: {said}")

    def fail(self, code):
        error = f'{code}: {{"message":"scripted {code}"}}'
        self.assistant([], "error", errorMessage=error)
        self.turn_end("error")
        if code != "500":
            return
        self.event("agent_end", messages=[], willRetry=True)
        self.event("auto_retry_start", attempt=1, maxAttempts=1, delayMs=10, errorMessage=error)
        self.event("turn_start")
        self.assistant([], "error", errorMessage=error)
        self.turn_end("error")
        self.event("auto_retry_end", success=False, attempt=1, finalError=error)

    def retry(self, waiting):
        """The first call fails and its retry is answered, then what waited, all in one run."""
        error = '500: {"message":"scripted 500"}'
        self.assistant([], "error", errorMessage=error)
        self.turn_end("error")
        self.event("agent_end", messages=[], willRetry=True)
        self.event("auto_retry_start", attempt=1, maxAttempts=3, delayMs=10, errorMessage=error)
        self.event("queue_update", steering=[], followUp=[waiting])
        self.event("agent_start")
        self.event("turn_start")
        self.say("answered", lambda: self.event("auto_retry_end", success=True, attempt=1))
        self.event("turn_start")
        self.event("queue_update", steering=[], followUp=[])
        self.message("user", block(waiting))
        self.say(f"echo: {waiting}")

    def act(self, text):
        kind, _, rest = text.partition(":")
        rest = rest.strip()
        if kind == "run":
            self.shell(rest)
            self.say("done")
        elif kind == "patch":
            self.patch(rest)
            self.say("done")
        elif kind == "slow":
            self.shell(f"sleep {float(rest)}")
            self.say("done")
        elif kind == "ask":
            self.ask()
        elif kind == "fail":
            self.fail(rest)
        elif kind == "retry":
            self.retry(rest)
        else:
            if text == "compact":
                self.event("compaction_start", reason="threshold")
                self.event("compaction_end", reason="threshold", aborted=False, willRetry=False)
            self.say(f"echo: {text}")

    def run(self, text):
        self.event("agent_start")
        self.event("turn_start")
        self.message("user", block(text))
        try:
            self.act(text)
            while True:
                # Under one lock, so that no steer comes between the last look and the end.
                with self.lock:
                    steered = self.take_steers()
                    if not steered:
                        return self.finish()
                self.event("turn_start")
                for text in steered:
                    self.message("user", block(text))
                self.say(f"echo: {steered[-1]}")
        except Aborted as stopped:
            # An answer that was cut has said it itself.
            if not stopped.args:
                self.assistant([], "aborted")
            self.turn_end("aborted")
        self.finish()

    def finish(self):
        with self.lock:
            aborted = self.aborted.is_set()
            self.event("agent_end", messages=[], willRetry=False)
            self.running = False
            self.event("agent_settled", aborted=aborted)
            for asked in self.abort_ids:
                self.response(asked)
            self.abort_ids = []

    def take_steers(self):
        with self.lock:
            taken, self.steers = self.steers, []
            if taken:
                self.event("queue_update", steering=[], followUp=[])
        return taken

    # Commands.

    def prompt(self, asked):
        text = asked.get("message", "")
        with self.lock:
            if self.running:
                if asked.get("streamingBehavior") != "steer":
                    return self.response(asked, error=BUSY)
                self.steers.append(text)
                self.event("queue_update", steering=list(self.steers), followUp=[])
                return self.response(asked, {"disposition": "queued"})
        if text == "/hello":
            self.event("extension_ui_request", id=str(uuid.uuid4()), method="notify",
                       message="hello handled", notifyType="info")
            return self.response(asked, {"disposition": "handled"})
        self.running = True
        self.aborted.clear()
        self.response(asked, {"disposition": "started"})
        threading.Thread(target=self.run, args=(text,), daemon=True).start()

    def commands(self):
        source = {"path": "fake", "source": "local", "scope": "user", "origin": "top-level"}
        return [{"name": "hello", "description": "Says hello", "source": "extension",
                 "sourceInfo": source}]

    def set_model(self, asked):
        wanted = (asked.get("provider"), asked.get("modelId"))
        found = [m for m in self.models if (m["provider"], m["id"]) == wanted]
        if not found:
            return self.response(asked, error="Model not found: %s/%s" % wanted)
        self.model = found[0]
        self.response(asked, self.model)

    def close(self):
        """Its input has ended."""
        self.aborted.set()
        self.kill()

    def state(self):
        data = {"thinkingLevel": self.level, "isStreaming": self.running,
                "isCompacting": self.compacting, "steeringMode": "one-at-a-time",
                "followUpMode": "one-at-a-time", "sessionId": self.id,
                "autoCompactionEnabled": True, "messageCount": len(self.messages),
                "pendingMessageCount": len(self.steers)}
        data["model"] = self.model or UNKNOWN
        if self.file:
            data["sessionFile"] = self.file
        return data

    def stats(self):
        roles = [message["role"] for message in self.messages]
        said = roles.count("assistant")
        data = {"sessionId": self.id, "userMessages": roles.count("user"),
                "assistantMessages": said, "toolCalls": roles.count("toolResult"),
                "toolResults": roles.count("toolResult"), "totalMessages": len(roles),
                "tokens": {"input": 1000 * said, "output": 40 * said, "cacheRead": 0,
                           "cacheWrite": 0, "total": 1040 * said},
                "cost": 0,
                "contextUsage": {"tokens": 1040, "contextWindow": 32000, "percent": 3.25}}
        if self.file:
            data["sessionFile"] = self.file
        return data

    def last_text(self):
        for message in reversed(self.messages):
            if message["role"] == "assistant":
                text = "".join(part.get("text", "") for part in message["content"])
                return {"text": text} if text else {}
        return {}

    def take(self, asked):
        kind = asked.get("type")
        time.sleep(self.script.get("delays", {}).get(kind, 0))
        error = self.script.get("errors", {}).get(kind)
        if error is not None:
            return self.response(asked, error=error)
        if kind == "get_state":
            self.response(asked, self.state())
        elif kind == "get_available_models":
            self.response(asked, {"models": self.models})
        elif kind == "get_commands":
            self.response(asked, {"commands": self.commands()})
        elif kind == "get_session_stats":
            self.response(asked, self.stats())
        elif kind == "get_last_assistant_text":
            self.response(asked, self.last_text())
        elif kind == "set_model":
            self.set_model(asked)
        elif kind == "set_thinking_level":
            level = asked.get("level") if asked.get("level") in LEVELS else "off"
            if level != self.level:
                self.level = level
                self.event("thinking_level_changed", level=level)
            self.response(asked)
        elif kind == "prompt":
            self.prompt(asked)
        elif kind == "clear_queue":
            with self.lock:
                given, self.steers = self.steers, []
                self.event("queue_update", steering=[], followUp=[])
                self.response(asked, {"steering": given, "followUp": []})
        elif kind == "abort":
            with self.lock:
                if not self.running:
                    return self.response(asked)
                self.abort_ids.append(asked)
                self.aborted.set()
            self.kill()
        elif kind == "compact":
            self.event("compaction_start", reason="manual")
            result = {"summary": "summary", "firstKeptEntryId": "1", "tokensBefore": 1040,
                      "estimatedTokensAfter": 100, "usage": usage(),
                      "details": {"readFiles": [], "modifiedFiles": []}}
            self.event("compaction_end", reason="manual", result=result, aborted=False,
                       willRetry=False)
            self.response(asked, result)
        else:
            self.response(asked, error=f"Unknown command: {kind}")


class Scripted(Words, Fake):
    """With the words of the screen tests, when fake.json says so."""


def serve():
    args = sys.argv[1:]
    home = os.environ["PI_CODING_AGENT_DIR"]
    script = {}
    try:
        with open(os.path.join(home, "fake.json"), encoding="utf-8") as file:
            script = json.load(file)
    except FileNotFoundError:
        pass
    if "--version" in args:
        print(script.get("version", VERSION))
        return
    if "dies" in script:
        sys.stderr.write(script["dies"] + "\n")
        sys.exit(1)
    given = Arguments(args)
    fake = Scripted(home, script, given)
    received = open(os.path.join(home, "fake-received.jsonl"), "a", encoding="utf-8")

    def keep(entry):
        received.write(json.dumps(placed(script, entry)) + "\n")
        received.flush()

    fake.keep = keep
    keep({"args": args, "cwd": os.getcwd(), "env": sorted(os.environ)})
    if given.mode is None and given.session_id:
        keep({"terminal": args})
        return fake.terminal()
    # With `--no-extensions` our file loads and nothing connects what it registers.
    servers = {}
    for path in given.extensions:
        if os.path.isfile(path):
            registered = asker.from_extension(path)
            if given.no_extensions and registered:
                fake.event("extension_error", extensionPath=path, event="register_mcp_server",
                           error="No loaded extension connects MCP servers")
            else:
                servers.update(registered)
    def terminate(sign, _):
        asker.stop_shells()
        signal.signal(sign, signal.SIG_DFL)
        os.kill(os.getpid(), sign)

    signal.signal(signal.SIGTERM, terminate)
    fake.asker.take(servers)
    for request in fake.script.get("openDialogs", []):
        fake.dialog(**request)
        # As the recorded tool: a question without a time is not waited for.
        if "timeout" not in request:
            return
    # A command that waits for the user must not keep the next line from being read.
    lines = queue.Queue()

    def work():
        while True:
            fake.take(lines.get())
            lines.task_done()

    threading.Thread(target=work, daemon=True).start()
    stopping = False
    try:
        for raw in sys.stdin:
            try:
                line = json.loads(raw)
            except ValueError:
                line = None
            if not isinstance(line, dict):
                sys.exit(1)
            keep(line)
            if line.get("type") == "extension_ui_response":
                if stopping:  # it was written after the stop, and must not overtake it
                    lines.join()
                    stopping = False
                waiting = fake.answers.get(line.get("id"))
                if waiting:
                    waiting.put(line)
            else:
                stopping = stopping or line.get("type") == "abort"
                lines.put(line)
    finally:
        asker.stop_shells()
        fake.close()


if __name__ == "__main__":
    serve()
