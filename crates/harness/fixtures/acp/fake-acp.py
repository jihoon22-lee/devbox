#!/usr/bin/env python3
"""OpenCode 2.6.3 and Antigravity 1.6.3 for tests: the Agent Client Protocol over pipes, without a model.

    fake-acp.py --as opencode    --dir D acp
    fake-acp.py --as antigravity --dir D [OPTIONS] acp --process-per-session
    fake-acp.py --as TOOL        --dir D --version
    fake-acp.py --as opencode    --dir D models --standalone
    fake-acp.py --as antigravity --dir D models
    fake-acp.py --as opencode    --dir D -s ID              the program of the user on a conversation: it
    fake-acp.py --as antigravity --dir D --conversation ID  answers every line once
    fake-acp.py --as plain       --dir D [ANYTHING]

It is started through a link or a two-line script named opencode or agy: the adapter knows OpenCode by that name.
D holds fake.json, read at the start, which changes what happens: version, signedOut, delays {method: seconds},
errors {method: {code, message, data}}, lacks [what OpenCode does not say of itself in a _meta] and failedLists (so
many lists of the models fail first). What the plain tool reads there is in fake_plain.py. The fake writes
received.jsonl (how each process was started and every line it got) and conversations.json there. Several processes
may share D: one that opens a conversation another one has open leaves a line in overlap.log. `past` in fake.json are
conversations that were there before (see `Record` in fake_words.py).
The OPTIONS of agy are --dangerously-skip-permissions, --sandbox and those a conversation drops without a word:
--model M, --effort E and --mode M.
The text of an instruction says what the "model" does: see fake_turns.py, or fake_words.py with "words": true in
fake.json. The recorded lines beside this folder, in opencode/ and antigravity/, are what every line here is held to.
"""

import contextlib
import fcntl
import json
import os
import signal
import sys
import threading
import time
import traceback

sys.dont_write_bytecode = True  # the folder is a part of the repository
from fake_plain import PlainAnswers  # noqa: E402
from fake_talk import new_id, now, still_run  # noqa: E402
from fake_turns import AntigravityTalk, OpenCodeTalk  # noqa: E402
from fake_words import AntigravityRecord, OpenCodeRecord, speaking  # noqa: E402
import asker  # noqa: E402

VERSIONS = {"opencode": "2.6.3", "antigravity": "1.6.3", "plain": "1.2.0"}
SKIP = "--dangerously-skip-permissions"
VARIABLES = ("OPENCODE_DISABLE_PROJECT_CONFIG", "OPENCODE_CONFIG_PROJECT_DISABLE", "OPENCODE_CONFIG_CONTENT")
DROPPED = ("--model", "--effort", "--mode")
UNSIGNED = "Error: Please sign in to view available models. Launch the CLI without arguments to sign in."
BAD_PARAMS, INTERNAL, SIGN_IN, NOT_FOUND = -32602, -32603, -32000, -32002


class Refused(Exception):
    """A request that is answered with an error."""

    def __init__(self, code, message, data=None):
        self.error = {"code": code, "message": message, **({} if data is None else {"data": data})}


class Folder:
    """The files of D."""

    past = {}  # what is known without conversations.json

    def __init__(self, path):
        self.path = path
        self.script = self.read("fake.json")
        self.words = self.script.get("words") is True

    def read(self, name):
        try:
            with open(os.path.join(self.path, name), encoding="utf-8") as file:
                return json.load(file)
        except FileNotFoundError:
            return {}

    def received(self, entry):
        if self.words:  # one record holds what several conversations were given
            entry = {"folder": os.getcwd(), **entry}
        with open(os.path.join(self.path, "received.jsonl"), "ab", 0) as file:
            file.write((json.dumps(entry, ensure_ascii=False) + "\n").encode())

    def lists(self):
        """How often the models were asked for, this time included."""
        with open(os.path.join(self.path, "received.jsonl"), encoding="utf-8") as file:
            return sum("models" in json.loads(line).get("arguments", []) for line in file)

    def conversations(self):
        return {**self.past, **self.read("conversations.json")}

    def keep(self, conversation, change=None, **changes):
        """Changes what is kept of a conversation, `change` as it is by now. One process at a time, and never half a
        file."""
        folder = os.open(self.path, os.O_RDONLY)
        try:
            fcntl.flock(folder, fcntl.LOCK_EX)
            kept = self.read("conversations.json")
            one = kept.setdefault(conversation, {**self.past.get(conversation, {})})
            one.update(changes, updatedAt=now())
            if change:
                change(one)
            path = os.path.join(self.path, "conversations.json")
            with open(path + ".new", "w", encoding="utf-8") as file:
                json.dump(kept, file, ensure_ascii=False, indent=1)
            os.replace(path + ".new", path)
        finally:
            os.close(folder)


class Fake:
    """The pipe. Everything that is not waiting holds `changed`, so no line falls between two that belong together."""

    TERMINATED = 0  # the exit code after SIGTERM. That of Antigravity is not recorded

    def __init__(self, folder, skips):
        self.folder, self.script, self.skips = folder, folder.script, skips
        self.changed = threading.Condition(threading.RLock())
        self.commands = []  # every command that was started
        self.requests = {}  # what is asked of the client, by its id, and the answer once it came
        self.talks = {}  # the open conversations
        self.announced = {}  # what the client can do

    def write_line(self, line):
        try:
            print(line, flush=True)
        except OSError:  # nobody reads
            self.end()

    def write(self, message):
        self.write_line(json.dumps({"jsonrpc": "2.0", **message}, ensure_ascii=False))

    def notify(self, method, params):
        self.write({"method": method, "params": params})

    def update(self, conversation, kind, fields):
        self.notify("session/update", {"sessionId": conversation, "update": {"sessionUpdate": kind, **fields}})

    def result(self, request, result):
        self.write({"id": request, "result": result})

    def error(self, request, code, message, data=None):
        self.write({"id": request, "error": Refused(code, message, data).error})

    def read_lines(self):
        for line in sys.stdin.buffer:
            message = json.loads(line)
            self.folder.received({"line": message})
            if "method" not in message:
                with self.changed:
                    if message["id"] in self.requests:  # else it was taken back
                        self.requests[message["id"]] = message
                        self.changed.notify_all()
                continue
            time.sleep(self.script.get("delays", {}).get(message["method"], 0))
            with self.changed:
                self.receive(message.get("id"), message["method"], message.get("params", {}))
        self.stop()

    def receive(self, request, method, params):
        handler = getattr(self, "on_" + method.strip("_").replace("/", "_"), None)
        try:
            if method in self.script.get("errors", {}):
                raise Refused(**self.script["errors"][method])
            if handler is None:
                raise Refused(-32601, f'"Method not found": {method}', {"method": method})
            handler(request, params)
        except Refused as refused:
            if request is not None:
                self.write({"id": request, "error": refused.error})

    def stop(self, sign=None):
        """The input was closed, or SIGTERM came."""
        # What holds the lock may be a write that nobody reads.
        if self.changed.acquire(timeout=1):
            for talk in list(self.talks.values()):
                talk.shut(sign)
        self.end(self.TERMINATED if sign else 0)

    def end(self, code=0):
        """Leaves no command behind, nor what one of them started."""
        asker.stop_shells()
        for command in list(self.commands):
            command.kill()
        # Killed is not gone yet: whoever looks once the fake has ended would still find it.
        groups = {command.process.pid for command in self.commands}
        end = time.monotonic() + 2
        while still_run(groups) and time.monotonic() < end:
            time.sleep(0.005)
        os._exit(code)

    def open(self, conversation):
        folder = self.folder.conversations()[conversation]["cwd"]
        if conversation in self.talks:
            self.talks[conversation].close()
        self.talks[conversation] = self.Talk(self, conversation, folder)

    def on_initialize(self, request, params):
        self.announced = params.get("clientCapabilities", {})
        self.result(request, self.introduction())

    def on_session_new(self, request, params):
        if not os.path.isabs(params["cwd"]):
            raise Refused(BAD_PARAMS, "Invalid params: cwd is not an absolute path")
        conversation = self.fresh()
        self.folder.keep(conversation, cwd=params["cwd"], texts=[], title="", **self.START)
        self.open(conversation)
        self.greet(request, conversation, {"sessionId": conversation})

    def on_session_set_config_option(self, request, params):
        conversation = self.talk(params).id
        now = self.folder.conversations()[conversation]
        self.folder.keep(conversation, **self.set(now, params["configId"], params["value"]))
        self.told_options(request, conversation)

    def on_session_cancel(self, _, params):
        if params["sessionId"] in self.talks:
            self.talks[params["sessionId"]].cancel()

    def on_session_prompt(self, request, params):
        self.talk(params).prompt(request, text_of(params))


def text_of(params):
    return "\n".join(part.get("text", "") for part in params["prompt"] if part.get("type") != "image")


def option(id, name, category, now, values, **more):
    about = {"id": id, "name": name, **more, "category": category, "type": "select"}
    return {**about, "currentValue": now, "options": values}


def named(values, names=None):
    return [{"value": value, "name": (names or {}).get(value, value.capitalize())} for value in values]


class OpenCode(OpenCodeRecord, Fake):
    Talk = OpenCodeTalk
    TERMINATED = 143
    START = {"model": "mock/m1", "effort": "default", "mode": "build"}
    MODELS = {
        "mock/m1": ("Mock / Mock One", ["low", "high"]),
        "mock/m2": ("Mock / Mock Two", ["low", "medium", "high"]),
    }
    MODES = {
        "build": "The default agent. Executes tools based on configured permissions.",
        "plan": "Read-only agent for exploring the codebase and planning work before implementation.",
    }
    COMMANDS = {
        "init": "guided AGENTS.md setup",
        "review": "review changes [commit|branch|pr], defaults to uncommitted",
        "compact": "summarize the conversation to free up context",
    }

    def fresh(self):
        return new_id("ses")

    def said(self, meta):
        return {name: value for name, value in meta.items() if name not in self.script.get("lacks", [])}

    def introduction(self):
        abilities = ("additionalDirectories", "close", "delete", "fork", "list", "resume")
        return {
            "protocolVersion": 1,
            "agentCapabilities": {
                "loadSession": True,
                "mcpCapabilities": {"http": True, "sse": False},
                "promptCapabilities": {"embeddedContext": True, "image": True},
                "sessionCapabilities": {ability: {} for ability in abilities},
                "_meta": self.said({"opencode/child-session-updates": True}),
            },
            "authMethods": [{
                "description": "Run `opencode auth login` in the terminal",
                "name": "Login with opencode",
                "id": "opencode-login",
            }],
            "_meta": self.said({"steering": {"supported": True}}),
            "agentInfo": {"name": "OpenCode", "version": version(self.folder, "opencode")},
        }

    def options(self, conversation):
        now = self.folder.conversations()[conversation]
        models = named(self.MODELS, {model: name for model, (name, _) in self.MODELS.items()})
        modes = [{**mode, "description": self.MODES[mode["value"]]} for mode in named(self.MODES)]
        efforts = named([*self.MODELS[now["model"]][1], "default"])
        about = "Available effort levels for this model"
        return {"configOptions": [
            option("model", "Model", "model", now["model"], models),
            option("effort", "Effort", "thought_level", now["effort"], efforts, description=about),
            option("mode", "Session Mode", "mode", now["mode"], modes),
        ]}

    def greet(self, request, conversation, reply):
        self.result(request, {**reply, **self.options(conversation)})
        commands = [{"name": name, "description": about} for name, about in self.COMMANDS.items()]
        self.update(conversation, "available_commands_update", {"availableCommands": commands})

    def told_options(self, request, conversation):
        self.result(request, self.options(conversation))

    def set(self, now, option, value):
        """What a value changes. An unknown one is refused, and the efforts are those of the model."""
        if option == "model":
            model, _, effort = value.partition("/")[2].partition("/")
            model = f"{value.partition('/')[0]}/{model}"
            if model in self.MODELS and (not effort or effort in self.MODELS[model][1]):
                return {"model": model, "effort": effort or "default"}
            data = {"providerId": value.partition("/")[0], "modelId": value}
        elif option == "effort":
            if value in (*self.MODELS[now["model"]][1], "default"):
                return {"effort": value}
            data = {"effort": value}
        elif option == "mode":
            if value in self.MODES:
                return {"mode": value}
            data = {"mode": value}
        else:
            raise Refused(BAD_PARAMS, f"Invalid params: unknown config option: {option}", {"configId": option})
        raise Refused(BAD_PARAMS, f"Invalid params: {option} not found: {value}", data)

    def talk(self, params):
        id = params["sessionId"]
        if id not in self.talks:
            raise Refused(BAD_PARAMS, f"Invalid params: session not found: {id}", {"sessionId": id})
        return self.talks[id]

    def look_up(self, params):
        """A conversation that is not open: it has to be of the folder."""
        id, folder = params["sessionId"], params["cwd"]
        kept = self.folder.conversations().get(id)
        if kept is None:
            raise Refused(BAD_PARAMS, f"Invalid params: session not found: {id}", {"sessionId": id})
        if kept["cwd"] != folder:
            data = {"sessionId": id, "cwd": folder, "directory": kept["cwd"]}
            raise Refused(BAD_PARAMS, f"Invalid params: session {id} does not belong to cwd: {folder}", data)

    def on_session_resume(self, request, params):
        self.look_up(params)
        self.open(params["sessionId"])
        self.greet(request, params["sessionId"], {})

    def on_session_close(self, request, params):
        """Of a conversation: its run ends. Of a subagent: the conversation hears how it ended."""
        id = params["sessionId"]
        for talk in self.talks.values():
            if id in talk.subagents:
                self.result(request, {})
                talk.close_subagent(id)
                return
        talk = self.talk(params)
        talk.close()
        self.changed.wait_for(lambda: talk.run is None)
        del self.talks[id]
        self.release(id)
        self.result(request, {})

    def on_session_steering(self, request, params):
        self.result(request, self.talk(params).steer(text_of(params)))


class Antigravity(AntigravityRecord, Fake):
    Talk = AntigravityTalk
    # Also with --dangerously-skip-permissions the mode is said to be the asking one.
    START = {"model": "gemini-4-neon", "effort": "high", "mode": "default"}
    MODELS = {
        "gemini-4-neon": ("Gemini 4 Neon", ["low", "medium", "high", "xhigh"]),
        "gemini-4-carbon": ("Gemini 4 Carbon", ["low", "medium", "high"]),
        "gemini-3.6-flash": ("Gemini 3.6 Flash", ["low", "medium", "high"]),
        "gemini-3.1-pro": ("Gemini 3.1 Pro", ["low", "high"]),
    }
    USUAL = {"gemini-4-carbon": "medium"}  # the effort a model starts with, unless it is high
    MODES = {
        "default": ("Default", "Ask before edits and commands, per your permission settings."),
        "accept-edits": ("Accept edits", "Approve file edits in the workspace without asking."),
        "plan": ("Plan", "Plan carefully before executing a task."),
    }
    COMMANDS = {
        "goal": "Run until the specified goal is completely finished.",
        "compact": "Compact the conversation now (summarize history to free up the context window).",
        "schedule": "Run an instruction on a recurring schedule or as a one-time timer.",
    }

    def fresh(self):
        return new_id()

    def introduction(self):
        sessions = {ability: {} for ability in ("resume", "close", "load", "list", "additionalDirectories", "fork")}
        ways = {
            "oauth-personal": ("Continue with Google", "Log in with your Google account"),
            "gemini-api-key": ("Gemini API key", "Use an API key with Gemini Developer API"),
        }
        more = {"tier": True, "systemPrompt": {"append": True}, "autoReview": True, "turnUsage": True}
        return {
            "protocolVersion": 1,
            "agentCapabilities": {
                "loadSession": True,
                "load_session": True,
                "promptCapabilities": {"image": True, "audio": True, "embeddedContext": True},
                "sessionCapabilities": sessions,
                "session_capabilities": sessions,
                "mcpCapabilities": {"http": True},
                "mcp_capabilities": {"http": True},
                "auth": {"logout": {}},
                "_meta": {"antigravity": more},
            },
            "agentInfo": {"name": "Antigravity ACP Server", "version": version(self.folder, "antigravity")},
            "authMethods": [{"id": id, "name": name, "description": about} for id, (name, about) in ways.items()],
        }

    def options(self, conversation):
        now = self.folder.conversations()[conversation]
        models = named(self.MODELS, {model: name for model, (name, _) in self.MODELS.items()})
        modes = [{"value": mode, "name": name, "description": about} for mode, (name, about) in self.MODES.items()]
        efforts = named(self.MODELS[now["model"]][1], {"xhigh": "Extra"})
        return {"configOptions": [
            option("model", "Model", "model", now["model"], models),
            option("thought_level", "Thinking Level", "thought_level", now["effort"], efforts),
            option("mode", "Mode", "mode", now["mode"], modes),
        ]}

    def offer(self, conversation):
        commands = [{"name": name, "description": about} for name, about in self.COMMANDS.items()]
        self.update(conversation, "available_commands_update", {"availableCommands": commands})

    def greet(self, request, conversation, reply):
        now = self.folder.conversations()[conversation]
        pairs = [(f"{model}-{effort}", pair_name(name, effort))
                 for model, (name, efforts) in self.MODELS.items() for effort in efforts]
        models = [{"modelId": id, "name": name} for id, name in pairs]
        modes = [{"id": mode, "name": name, "description": about} for mode, (name, about) in self.MODES.items()]
        self.result(request, {
            **reply,
            "models": {"availableModels": models, "currentModelId": f"{now['model']}-{now['effort']}"},
            "modes": {"currentModeId": now["mode"], "availableModes": modes},
            **self.options(conversation),
        })
        self.offer(conversation)

    def told_options(self, request, conversation):
        options = self.options(conversation)
        self.result(request, options)
        self.update(conversation, "config_option_update", options)
        self.offer(conversation)

    def set(self, now, option, value):
        name, efforts = self.MODELS[now["model"]]
        if option == "model" and value in self.MODELS:
            return {"model": value, "effort": self.USUAL.get(value, "high")}
        if option == "thought_level" and value in efforts:
            return {"effort": value}
        if option == "mode" and value in self.MODES:
            return {"mode": value}
        said = {
            "model": f"Unknown model ID: {value}",
            "thought_level": f'Thinking level "{value}" is not offered for model "{name}"',
            "mode": f"Unknown mode: {value}",
        }
        raise Refused(BAD_PARAMS, said.get(option, f"Unknown config option: {option}"))

    def talk(self, params):
        id = params["sessionId"]
        if id not in self.talks or self.talks[id].dead:
            raise Refused(NOT_FOUND, f"Session not found: {id}")
        return self.talks[id]

    def look_up(self, params):
        """In any folder."""
        if params["sessionId"] not in self.folder.conversations():
            raise Refused(NOT_FOUND, f"Session not found: {params['sessionId']}")

    def on_session_new(self, request, params):
        if self.script.get("signedOut"):
            raise Refused(SIGN_IN, "Authentication required")
        super().on_session_new(request, params)
        conversation = list(self.talks)[-1]
        self.update(conversation, "usage_update", {"used": 0, "size": self.Talk.SIZE})

    def on_session_resume(self, request, params):
        """In any folder. The settings go back to the tool's own."""
        id = params["sessionId"]
        kept = self.folder.conversations().get(id)
        if kept is None:
            raise Refused(INTERNAL, f"Failed to read session {id}; retry, or load it with session/load")
        self.folder.keep(id, **self.START)
        self.open(id)
        self.update(id, "session_info_update", {"title": kept["title"]})
        self.greet(request, id, {"sessionId": id})


class Plain(PlainAnswers, Fake):
    """A tool that a user registered."""


def pair_name(name, effort):
    return f"{name} ({'XHigh' if effort == 'xhigh' else effort.capitalize()})"


def version(folder, tool):
    return folder.script.get("version", VERSIONS[tool])


def tool_of(folder, name):
    tool = {"opencode": OpenCode, "antigravity": Antigravity, "plain": Plain}[name]
    return speaking(tool) if folder.words else tool


def list_models(folder, tool):
    if folder.lists() <= folder.script.get("failedLists", 0):
        print("Error: database is locked", file=sys.stderr)  # not recorded
        return 1
    if tool == "opencode":
        print("\n".join(tool_of(folder, tool).MODELS))
        return 0
    print("Fetching available models...", file=sys.stderr)
    if folder.script.get("signedOut"):
        print(UNSIGNED, file=sys.stderr)
        return 1
    for model, (name, efforts) in tool_of(folder, tool).MODELS.items():
        for effort in efforts:
            print(f"{model}-{effort}\t{pair_name(name, effort)}")
    return 0


def serve(folder, tool, skips):
    fake = tool_of(folder, tool)(folder, skips)

    def fault(failed):
        """A fault of the fake ends it: a test must not wait for a thread that is gone."""
        traceback.print_exception(failed.exc_type, failed.exc_value, failed.exc_traceback)
        sys.stderr.flush()
        fake.end(1)

    threading.excepthook = fault
    # This thread only waits, so that SIGTERM never comes in the middle of what it writes.
    signal.signal(signal.SIGTERM, lambda *_: fake.stop(signal.SIGTERM))
    threading.Thread(target=fake.read_lines, daemon=True).start()
    while True:
        signal.pause()


def without_options(words):
    """What is left of the words for agy. The one that skips every question counts, and is looked at before."""
    left, words = [], iter(words)
    for word in words:
        if word in DROPPED:
            next(words, None)
        elif word not in (SKIP, "--sandbox"):
            left.append(word)
    return left


def run(words):
    given = words
    if len(words) < 4 or words[0] != "--as" or words[1] not in VERSIONS or words[2] != "--dir":
        print(f"fake-acp.py: --as TOOL --dir D come first: {words}", file=sys.stderr)
        return 1
    tool, folder, words = words[1], Folder(words[3]), words[4:]
    folder.received({
        "arguments": given,
        "cwd": os.getcwd(),
        "names": sorted(os.environ),
        "opencode": {name: os.environ[name] for name in VARIABLES if name in os.environ},
    })
    skips = tool == "antigravity" and SKIP in words
    if tool == "antigravity":
        words = without_options(words)
    if words == ["--version"]:
        print(version(folder, tool))
        return 0
    if tool == "plain":  # its arguments are the user's own
        serve(folder, tool, skips)
    flag = {"opencode": "-s", "antigravity": "--conversation"}[tool]
    if flag in words[:-1]:
        folder.received({"terminal": words})
        return tool_of(folder, tool)(folder, skips).terminal(words[words.index(flag) + 1])
    if words == {"opencode": ["models", "--standalone"], "antigravity": ["models"]}[tool]:
        return list_models(folder, tool)
    if words == {"opencode": ["acp"], "antigravity": ["acp", "--process-per-session"]}[tool]:
        serve(folder, tool, skips)
    print(f"unknown arguments: {' '.join(words)}", file=sys.stderr)
    return 1


if __name__ == "__main__":
    with contextlib.suppress(BrokenPipeError):
        sys.exit(run(sys.argv[1:]))
