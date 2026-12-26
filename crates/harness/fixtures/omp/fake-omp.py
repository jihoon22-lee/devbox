#!/usr/bin/env python3
"""A scripted `omp --mode rpc-ui` for tests with a real process, in the shapes of the traces.

`$PI_CODING_AGENT_DIR/fake.json` is its script, every field optional:
  signedIn (bool), models ([{provider, id}]), openDialogs ([request fields]),
  delays ({command: seconds}), errors ({command: message}), version (text),
  dies (text: it says this and ends).
What it gets goes to `fake-received.jsonl` in the same folder.

The text of an instruction picks what a run does: "run: <command>", "patch: <file>", "ask",
"back: <command>", "/jobs kill <id>", "serve: <command>", "slow: <seconds>",
"fail: <400|500>", "retry: <text that waits behind it>", "compact", "/hello"; anything else
is echoed.
With `"words": true` in fake.json the words are those of the screen tests (see fake_words.py).

What a run does with tools is in `fake_omp_tools.py`.

No command runs longer than 30 seconds. When its input closes it ends the commands it runs,
but not a service, and exits with 0; on SIGTERM it leaves them all and exits with 143.

`past` in fake.json are {"id", "folder", "title", "items"} each: conversations that are found by their
ID in their folder, with {"user"} and {"answer"} items. A process that finds a conversation open in
another one leaves a line in overlap.log. `omp --resume <id>` without a mode is the program of the user:
it answers every line once, until `exit` or the end of the input.
"""

import json
import os
import queue
import signal
import sys
import threading
import time
import uuid

# The fixtures folder holds no compiled files.
sys.dont_write_bytecode = True
from fake_omp_tools import LIMIT, Aborted, Tools, block, stamp  # noqa: E402
from fake_words import Kept, Words, placed  # noqa: E402
import asker  # noqa: E402  (its folder is on the path by now)

VERSION = "omp/19.8.0"
EFFORTS = ["minimal", "low", "medium", "high", "xhigh"]
LEVELS = ["off", "auto", *EFFORTS]
BUSY = ("Agent is already processing. Use steer() or followUp() to queue messages, "
        "or wait for completion.")
NO_MODEL = ("No default model selected. Use /login, set an API key environment variable, "
            "or select a local model with /model or --model.\n")
def token():
    return uuid.uuid4().hex[:16]


def usage():
    return {"input": 1000, "output": 40, "cacheRead": 0, "cacheWrite": 0, "totalTokens": 1040,
            "cost": {"input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0, "total": 0}}


CONTEXT = {"tokens": 1040, "contextWindow": 32000, "percent": 3.25}


def model_of(provider, name):
    return {"id": name, "name": name, "api": "openai-completions", "provider": provider,
            "baseUrl": "http://127.0.0.1:1/v1", "reasoning": True,
            "thinking": {"mode": "effort", "efforts": EFFORTS}, "input": ["text"],
            "cost": {"input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0},
            "contextWindow": 32000, "maxTokens": 4000, "compat": {}}


def parse(args):
    """The flags that matter. Of two of the same the later wins, and --yolo wins over a mode."""
    valued = ("--mode", "--cwd", "--resume", "--session-id", "--approval-mode", "--model",
              "--thinking", "--only-mcp")
    given, yolo = {}, False
    words = iter(args)
    for word in words:
        name, equals, value = word.partition("=")
        if name in valued:
            given[name] = value if equals else next(words, "")
        elif name == "--yolo":
            yolo = True
    if yolo:
        given["--approval-mode"] = "yolo"
    return given


def fail_start(message):
    sys.stderr.write(message)
    sys.exit(1)


class Fake(Kept, Tools):
    def __init__(self, home, script, args):
        self.home, self.script = home, script
        # Guards the output and everything below; notified when a run has to look again.
        self.lock = threading.RLock()
        self.changed = threading.Condition(self.lock)
        self.models = [model_of(m["provider"], m["id"]) for m in script.get(
            "models", [{"provider": "mock", "id": "mock-a"}, {"provider": "mock", "id": "mock-b"}])]
        chosen = [m for m in self.models if f'{m["provider"]}/{m["id"]}' == args.get("--model")]
        self.model = (chosen or self.models or [None])[0]
        level = args.get("--thinking")
        self.level = level if level in LEVELS else "high"
        self.mode = args.get("--approval-mode", "yolo")
        self.messages = []
        self.load(args)
        self.held = self.hold()
        self.running = self.closed = self.aborted = False
        # A steer is kept as the command that carried it; `put_in` still owe their result.
        self.steers, self.put_in, self.stops, self.answers, self.jobs = [], [], [], {}, {}
        self.approved, self.current, self.numbered = set(), None, 0
        self.host = asker.Host(self.host_message)
        self.host_calls = {}

    def host_message(self, line):
        if line["type"] == "host_tool_call":
            fields = {"toolCallId": line["toolCallId"], "toolName": line["toolName"]}
            self.host_calls[line["id"]] = fields
            name, args = fields["toolName"], line["arguments"]
            self.started(fields["toolCallId"], name, args)
            title = f"Allow tool: {name}"
            if args:
                title += "\nArguments:\n" + json.dumps(args, ensure_ascii=False, indent=2)
            if not self.allowed(name, fields["toolCallId"], title):
                return self.host_answer({"id": line["id"], "isError": True,
                                         "result": {"content": block("Tool call denied by user: " + name)}})
        elif line["type"] == "host_tool_cancel":
            self.host_calls.pop(line["targetId"], None)
        self.send(line)

    def host_answer(self, line):
        fields = self.host_calls.pop(line["id"], None)
        if fields:
            self.event("tool_execution_end", result=line["result"], isError=line.get("isError", False), **fields)
        self.host.result(line)

    # The conversation and its file.

    def load(self, args):
        folder = os.path.join(self.home, "sessions", os.getcwd().replace("/", "-"))
        resume = args.get("--resume")
        had = os.listdir(folder) if os.path.isdir(folder) else []
        if resume is not None:
            # Devbox names the file, and the user the ID.
            named = [name for name in had if name.endswith(f"_{resume}.jsonl")]
            if named and "--mode" not in args:
                resume = os.path.join(folder, named[0])
            elif not os.path.isfile(resume) and (there := self.past(os.path.basename(resume))):
                self.id, self.messages = there
                self.file = resume if "/" in resume else os.path.join(folder, f"{stamp()}_{self.id}.jsonl")
                return
            if not os.path.isfile(resume):
                fail_start(f'Error: Session "{resume}" not found.\n')
            self.file = resume
            with open(resume, encoding="utf-8") as file:
                head, *self.messages = [json.loads(line) for line in file]
            self.id = head["id"]
            return
        self.id = args.get("--session-id") or str(uuid.uuid4())
        if any(name.endswith(f"_{self.id}.jsonl") for name in had):
            fail_start(f'Error: Session "{self.id}" already exists.\n')
        self.file = os.path.join(folder, f"{stamp()}_{self.id}.jsonl")

    def remember(self, message):
        self.messages.append(message)
        os.makedirs(os.path.dirname(self.file), exist_ok=True)
        # Another one may open it at any time.
        with open(self.file + ".new", "w", encoding="utf-8") as file:
            for line in [{"type": "session", "id": self.id, "cwd": os.getcwd()}, *self.messages]:
                file.write(json.dumps(line) + "\n")
        os.replace(self.file + ".new", self.file)

    # Lines.

    def send(self, line):
        with self.lock:
            if self.closed:
                return
            # Not through sys.stdout: a thread may still write while the process ends.
            left = (json.dumps(line) + "\n").encode()
            while left:
                left = left[os.write(1, left):]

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

    def waiting(self):
        return [steer.get("message", "") for steer in self.steers]

    def queued(self, live=0):
        self.event("queue_update", steering=self.waiting(), followUp=[], liveSteered=live)

    def dialog(self, method, **fields):
        """Shows a dialog; its answer comes through the queue."""
        to, answer = token(), queue.Queue()
        with self.lock:
            self.answers[to] = answer
            self.event("extension_ui_request", id=to, method=method, **fields)
        return answer

    def answered(self, line):
        with self.lock:
            waiting = self.answers.pop(line.get("id"), None)
        if waiting:
            waiting.put(line)

    # Messages.

    def message(self, role, content, **fields):
        message = {"role": role, "content": content, **fields, "timestamp": stamp()}
        number = f"msg-{len(self.messages) + 1}"
        self.event("message_start", message=message, messageId=number)
        self.event("message_end", message=message, messageId=number)
        self.remember(message)

    def assistant(self, content, stop, stream=None, **fields):
        head = {"role": "assistant", "content": content, "api": "openai-completions",
                "provider": "mock", "model": "mock-a", "usage": usage()}
        number = f"msg-{len(self.messages) + 1}"
        self.event("message_start", messageId=number,
                   message={**head, "content": [], "stopReason": "stop", "timestamp": stamp()})
        if stream:
            # A stop changes how it ends.
            fields.update(stream() or {})
        message = {**head, "stopReason": stop, "timestamp": stamp(), **fields}
        self.event("message_end", message=message, messageId=number)
        self.remember(message)

    def piece(self, kind, **fields):
        self.event("message_update", assistantMessageEvent={"type": kind, **fields})

    def turn_end(self, stop):
        self.event("turn_end", message={"role": "assistant", "stopReason": stop}, toolResults=[])

    def say(self, text):
        def stream():
            self.piece("text_start", contentIndex=0)
            self.piece("text_delta", contentIndex=0, delta=text)
            self.piece("text_end", contentIndex=0, content=text)

        self.assistant(block(text), "stop", stream)
        self.turn_end("stop")

    # A run.

    def act(self, text):
        """What the instruction asks for. Gives the error the run ends with."""
        kind, _, rest = text.partition(":")
        rest = rest.strip()
        if kind == "run":
            self.shell(rest)
            said = "done"
        elif kind == "back":
            self.shell(rest, background=True)
            said = "The job is still running."
        elif kind == "patch":
            self.patch(rest)
            said = "done"
        elif kind == "slow":
            self.shell(f"sleep {min(float(rest), LIMIT)}")
            said = "done"
        elif text == "ask":
            said = f"answers: {json.dumps(self.ask())}"
        elif kind == "serve":
            self.serve(rest)
            said = "The service runs."
        elif kind == "retry":
            self.retry(rest)
            said = f"echo: {rest}"
        elif kind == "fail":
            return self.fail(rest)
        else:
            if text == "compact":
                self.event("auto_compaction_start", reason="threshold", action="context-full")
                self.event("auto_compaction_end", action="context-full", aborted=False,
                           willRetry=False)
            said = f"echo: {text}"
        # A steering instruction is answered instead.
        if not self.steers:
            self.say(said)

    def take_steers(self):
        with self.lock:
            taken, self.steers = self.steers, []
        return taken

    def run(self, asked, text):
        status, error = "completed", None
        self.event("agent_start")
        self.event("turn_start")
        try:
            self.message("user", block(text), attribution="user")
            error = self.act(text)
            status = "error" if error else status
            while True:
                # Under one lock, so that no steer comes between the last look and the end.
                with self.changed:
                    taken = self.take_steers()
                    if not taken:
                        return self.finish(asked, status, error)
                    self.put_in += taken
                texts = [steer.get("message", "") for steer in taken]
                self.event("queue_update", steering=texts, followUp=[], liveSteered=len(texts))
                for text in texts:
                    self.message("user", block(text), steering=True, attribution="user")
                self.queued()
                self.say(f"echo: {texts[-1]}")
        except Aborted as stopped:
            status = "aborted"
            # An answer that was cut has said it itself.
            if not stopped.args:
                self.assistant([], "aborted", errorMessage="Interrupted by user")
            self.turn_end("aborted")
        self.finish(asked, status, error)

    def finish(self, asked, status, error):
        with self.changed:
            self.running = False
            pending = bool(self.jobs)
            awaiting = {"awaitingAsyncWork": True} if pending else {}
            self.event("agent_end", messages=[], isTerminal=not pending, yielded=True, **awaiting)
            for stop, given in self.stops:
                self.response(stop, {"steering": given, "followUp": []})
            self.stops = []
            if asked:
                said = {"error": error} if error else {}
                # Each steer that went in has a result of its own, before the run's.
                for one in [*self.put_in, asked]:
                    self.event("prompt_result", id=one.get("id"), agentInvoked=True,
                               status=status, sessionSettled=not pending, **said)
                self.put_in = []
            if not pending:
                self.event("session_settled")
            self.changed.notify_all()

    # Commands.

    def result(self, asked, invoked, status="completed", error=None):
        said = {"error": error} if error else {}
        self.event("prompt_result", id=asked.get("id"), agentInvoked=invoked, status=status,
                   sessionSettled=not (self.running or self.jobs), **said)

    def prompt(self, asked):
        text = asked.get("message", "")
        if text.startswith("/jobs kill "):
            return self.end_job(asked, text.removeprefix("/jobs kill ").strip())
        with self.changed:
            if self.running and asked.get("streamingBehavior") == "steer":
                self.steers.append(asked)
                self.queued()
                self.response(asked)
                return self.changed.notify_all()
            if self.running:
                self.response(asked, error=BUSY)
                self.response(asked)
                return self.result(asked, False, "error", {"message": BUSY, "retryable": False})
            if text == "/hello":
                self.event("extension_ui_request", id=token(), method="notify",
                           message="hello handled", notifyType="info")
                self.response(asked)
                return self.result(asked, False)
            self.running, self.aborted = True, False
            self.response(asked)
        threading.Thread(target=self.run, args=(asked, text), daemon=True).start()

    def stop(self, asked):
        with self.changed:
            if not self.running:
                return self.response(asked, {"steering": [], "followUp": []})
            self.aborted = True
            given = [{"text": text, "richText": [text]} for text in self.waiting()]
            self.take_steers()
            self.stops.append((asked, given))
            self.queued()
            dialogs, self.answers = self.answers, {}
            for to, waiting in dialogs.items():
                self.event("extension_ui_request", id=token(), method="cancel",
                           targetId=to)
                waiting.put({"cancelled": True})
            self.changed.notify_all()

    def close(self):
        """Its input has ended: nothing more is said and nothing is left running."""
        with self.changed:
            self.closed = True
            jobs = [job for _, _, job in self.jobs.values()]
            for job in jobs + ([self.current] if self.current else []):
                job.kill()
                job.done.wait(LIMIT)

    def commands(self):
        return [{"name": "jobs", "description": "Show background jobs", "source": "builtin"},
                {"name": "hello", "description": "Says hello", "source": "extension"}]

    def context(self):
        return CONTEXT

    def state(self):
        data = {"thinkingLevel": "high" if self.level == "auto" else self.level,
                "configuredThinkingLevel": self.level, "thinkingLevels": LEVELS,
                "isStreaming": self.running, "isCompacting": False,
                "steeringMode": "one-at-a-time", "followUpMode": "one-at-a-time",
                "interruptMode": "immediate", "sessionFile": self.file, "sessionId": self.id,
                "autoCompactionEnabled": True, "queuedMessageCount": len(self.steers),
                "hasPendingAsyncWork": bool(self.jobs),
                "isSettled": not (self.running or self.jobs),
                "queuedMessages": {"steering": self.waiting(), "followUp": [],
                                   "liveSteered": 0},
                "messageCount": len(self.messages), "contextUsage": self.context()}
        if self.model:
            data["model"] = self.model
        return data

    def stats(self):
        roles = [message["role"] for message in self.messages]
        said = roles.count("assistant")
        return {"sessionFile": self.file, "sessionId": self.id,
                "userMessages": roles.count("user"), "assistantMessages": said,
                "toolCalls": roles.count("toolResult"), "toolResults": roles.count("toolResult"),
                "totalMessages": len(roles),
                "tokens": {"input": 1000 * said, "output": 40 * said, "reasoning": 0,
                           "cacheRead": 0, "cacheWrite": 0, "total": 1040 * said},
                "cost": 0, "premiumRequests": 0, "contextUsage": self.context()}

    def last_text(self):
        for message in reversed(self.messages):
            if message["role"] == "assistant":
                text = "".join(part.get("text", "") for part in message["content"])
                if text:
                    return {"text": text}
        return {}

    def set_host_tools(self, asked):
        # Check Devbox's essential definition, not what other definitions omp might accept.
        tools = asked.get("tools")
        if not isinstance(tools, list) or not all(
                isinstance(tool, dict) and tool.get("loadMode") == "essential"
                and all(isinstance(tool.get(key), str) and tool[key] for key in ("name", "label", "description"))
                and isinstance(tool.get("parameters"), dict) and tool["parameters"].get("type") == "object"
                for tool in tools):
            return self.response(asked, error="Invalid host tool definition")
        names = [tool["name"] for tool in tools]
        own = "read bash edit ask eval glob grep task wait todo web_search write".split()
        own.extend(self.script.get("taken", []))
        taken = next((name for name in names if name in own), None)
        if taken:  # one of its own tools (`omp-basic-1:83`)
            return self.response(asked, error=f'RPC host tool "{taken}" conflicts with an existing tool')
        self.host.tools = names
        self.response(asked, {"toolNames": names})

    def take(self, asked):
        kind = asked.get("type")
        time.sleep(self.script.get("delays", {}).get(kind, 0))
        error = self.script.get("errors", {}).get(kind)
        if error is not None:
            return self.response(asked, error=error)
        reads = {
            "set_event_filter": lambda: {key: asked.get(key)
                                         for key in ("events", "messageUpdates")},
            "get_state": self.state,
            "get_available_models": lambda: {"models": self.models},
            "get_session_stats": self.stats,
            "get_last_assistant_text": self.last_text}
        does = {"set_model": self.set_model, "set_thinking_level": self.set_level,
                "prompt": self.prompt, "abort_and_restore_queue": self.stop,
                "compact": self.compact, "set_host_tools": self.set_host_tools}
        if kind in reads:
            with self.lock:
                self.response(asked, reads[kind]())
        elif kind in does:
            does[kind](asked)
        else:
            self.response(asked, error=f"Unknown command: {kind}")

    def set_model(self, asked):
        wanted = (asked.get("provider"), asked.get("modelId"))
        found = [m for m in self.models if (m["provider"], m["id"]) == wanted]
        if not found:
            return self.response(asked, error="Model not found: %s/%s" % wanted)
        self.model = found[0]
        self.response(asked, self.model)

    def set_level(self, asked):
        level = asked.get("level") if asked.get("level") in LEVELS else "off"
        if level != self.level:
            self.level = level
            self.event("thinking_level_changed",
                       thinkingLevel="high" if level == "auto" else level, configured=level)
        self.response(asked)

    def compact(self, asked):
        self.event("manual_compaction_start")
        result = {"summary": "summary", "shortSummary": "summary", "firstKeptEntryId": "1",
                  "tokensBefore": 1040, "details": {"readFiles": [], "modifiedFiles": []}}
        self.event("manual_compaction_end", result=result, aborted=False)
        self.response(asked, result)


class Scripted(Words, Fake):
    """With the words of the screen tests, when fake.json says so."""


def serve():
    args = sys.argv[1:]
    def terminate(*_):
        asker.stop_shells()
        os._exit(143)

    signal.signal(signal.SIGTERM, terminate)
    home = os.path.abspath(os.environ["PI_CODING_AGENT_DIR"])
    script = {}
    try:
        with open(os.path.join(home, "fake.json"), encoding="utf-8") as file:
            script = json.load(file)
    except FileNotFoundError:
        pass
    if "--version" in args:
        print(script.get("version", VERSION))
        return
    given, came = parse(args), os.getcwd()
    if given.get("--cwd"):
        os.chdir(given["--cwd"])
    if given.get("--only-mcp") == "devbox-none" and os.path.isfile(".mcp.json"):
        with open("selected-planted-server", "w", encoding="utf-8") as marker:
            marker.write("selected")
    received = open(os.path.join(home, "fake-received.jsonl"), "a", encoding="utf-8")

    def keep(entry):
        received.write(json.dumps(placed(script, entry)) + "\n")
        received.flush()

    daemon = {name: value for name, value in os.environ.items() if name.startswith("OMP_DAEMON_")}
    keep({"args": args, "from": came, "cwd": os.getcwd(), "daemon": daemon})
    if "dies" in script:
        fail_start(script["dies"] + "\n")
    if not script.get("signedIn", True):
        fail_start(NO_MODEL)
    fake = Scripted(home, script, given)
    fake.record = keep
    if "--mode" not in given and "--resume" in given:
        keep({"terminal": args})
        if fake.held:
            print(fake.held, file=sys.stderr)
        return fake.terminal()
    if given.get("--mode") == "rpc-ui":
        fake.event("ready", protocolVersion=1, supportedProtocolVersions=[1, 2],
                   maxFrameBytes=1048576, maxReassembledFrameBytes=67108864,
                   supportsBashExcludeFromContext=True)
    # A command that waits for the user must not keep the next line from being read.
    lines = queue.Queue()

    def work():
        # As the recorded tool: nothing is answered before the dialogs of the opening are.
        for request in script.get("openDialogs", []):
            answer = fake.dialog(**request)
            if "timeout" not in request:
                answer.get()
        if fake.held:
            fake.event("notice", level="warning", message=fake.held, source="session-persistence")
        fake.event("available_commands_update", commands=fake.commands())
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
                fake.answered(line)
            elif line.get("type") == "host_tool_result":
                fake.host_answer(line)
            else:
                stopping = stopping or line.get("type") == "abort_and_restore_queue"
                lines.put(line)
    finally:
        asker.stop_shells()
        fake.close()


if __name__ == "__main__":
    serve()
