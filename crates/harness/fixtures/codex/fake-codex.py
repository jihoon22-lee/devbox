#!/usr/bin/env python3
"""A stand-in for `codex app-server` 0.180.0 that answers in the shape of the recorded traces.

Options before `app-server` are ignored, as Codex ignores most of them. A version in fake.json
above 0.180.0 loses the methods listed in `missing`, and `schemaFails` makes
`app-server generate-json-schema` exit with 1.

`fake-codex.py app-server` reads $CODEX_HOME/fake.json and writes down what it was given in
$CODEX_HOME/fake-received.jsonl. Threads are kept in $CODEX_HOME/fake-threads/. The text of an
instruction picks what a turn does: `run: <command>`, `patch: <file>`, `ask`, `slow: <seconds>`,
`hold: <file>` (echoed once the file is there), `fail: <code>`, `compact`, else it is echoed.
`completions` in fake.json sends `turn/completed` that often, and `completedAt` is its time.
`broken` is written to the standard error by an app server that then exits with 1.
"""

import fcntl
import json
import os
import signal
import subprocess
import sys
import threading
import time

VERSION = "0.180.0"
MODELS = [{
    "id": "fake-model", "model": "fake-model", "displayName": "Fake", "hidden": False,
    "supportedReasoningEfforts": [{"reasoningEffort": "medium", "description": "medium"}],
    "defaultReasoningEffort": "medium", "isDefault": True,
}]
SANDBOXES = {"read-only": "readOnly", "workspace-write": "workspaceWrite",
             "danger-full-access": "dangerFullAccess"}


# What `generate-json-schema` names, by file.
METHODS = {
    "ClientRequest.json": [
        "initialize", "account/read", "model/list", "config/read", "skills/list",
        "thread/start", "thread/resume", "thread/read", "thread/turns/list", "thread/items/list",
        "thread/compact/start", "thread/backgroundTerminals/list",
        "thread/backgroundTerminals/terminate", "turn/start", "turn/steer", "turn/interrupt"],
    "ServerRequest.json": [
        "item/commandExecution/requestApproval", "item/fileChange/requestApproval",
        "item/permissions/requestApproval", "item/tool/requestUserInput",
        "mcpServer/elicitation/request"],
}


class Rpc(Exception):
    def __init__(self, message, code=-32600):
        super().__init__(message)
        self.code = code


def settings():
    """$CODEX_HOME/fake.json, which need not be there."""
    try:
        with open(os.path.join(os.environ.get("CODEX_HOME", ""), "fake.json")) as file:
            return json.load(file)
    except FileNotFoundError:
        return {}


class Server:
    def __init__(self):
        self.home = os.environ["CODEX_HOME"]
        self.setup = settings()
        self.lock = threading.RLock()
        self.out = threading.Lock()
        self.thread = None
        self.held = None
        self.turn = None
        self.waiting = {}
        self.asked = 0
        self.commands = {}
        self.queued_compaction = False

    # Lines out.
    def send(self, message):
        with self.out:
            try:
                sys.stdout.write(json.dumps(message) + "\n")
                sys.stdout.flush()
            except OSError:
                self.leave()

    def note(self, method, **params):
        params.setdefault("threadId", self.thread["id"])
        self.send({"method": method, "params": params})

    def record(self, entry):
        with open(os.path.join(self.home, "fake-received.jsonl"), "a") as file:
            file.write(json.dumps(entry) + "\n")

    def leave(self, *_):
        for command in list(self.commands.values()):
            command.kill()
        os._exit(0)

    def number(self):
        """Counted in the home folder, so ids repeat from run to run and two servers never
        give the same one."""
        with open(os.path.join(self.home, "fake-counter"), "a+") as file:
            fcntl.flock(file, fcntl.LOCK_EX)
            file.seek(0)
            number = int(file.read() or 0) + 1
            file.seek(0)
            file.truncate()
            file.write(str(number))
        return number

    # Threads.
    def path(self, thread, suffix=".json"):
        folder = os.path.join(self.home, "fake-threads")
        os.makedirs(folder, exist_ok=True)
        return os.path.join(folder, os.path.basename(thread) + suffix)

    def hold(self, thread):
        """One server writes a thread at a time."""
        if self.held:
            return
        file = open(self.path(thread, ".lock"), "w")
        try:
            fcntl.flock(file, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except OSError:
            file.close()
            raise Rpc(f"thread {thread} already has an active writer")
        self.held = file

    def save(self):
        with self.lock:
            with open(self.path(self.thread["id"]), "w") as file:
                json.dump(self.thread, file)

    def settings(self):
        return {key: self.thread[key] for key in
                ("approvalPolicy", "approvalsReviewer", "activePermissionProfile", "model")}

    def sandbox(self, mode, write):
        kind = SANDBOXES.get(mode, "workspaceWrite")
        sandbox = {"type": kind}
        if kind == "workspaceWrite":
            sandbox.update({
                "writableRoots": write.get("writable_roots", []),
                "networkAccess": write.get("network_access", False),
                "excludeTmpdirEnvVar": write.get("exclude_tmpdir_env_var", False),
                "excludeSlashTmp": write.get("exclude_slash_tmp", False),
            })
        elif kind == "readOnly":
            sandbox["networkAccess"] = False
        return sandbox

    def open_thread(self, params, thread):
        config = params.get("config", {})
        profile = params.get("permissions")
        thread.update({
            "approvalPolicy": params.get("approvalPolicy", "on-request"),
            "approvalsReviewer": params.get("approvalsReviewer", "user"),
            "sandbox": self.sandbox(params.get("sandbox"),
                                    config.get("sandbox_workspace_write", {})),
            "activePermissionProfile": {"id": profile} if profile else None,
            "model": params.get("model", "fake-model"),
            "reasoningEffort": config.get("model_reasoning_effort", "medium"),
        })
        thread.update(self.setup.get("reply", {}))
        self.thread = thread
        reply = {key: thread[key] for key in
                 ("approvalPolicy", "approvalsReviewer", "sandbox", "activePermissionProfile",
                  "model", "reasoningEffort")}
        reply["thread"] = self.described()
        reply["cwd"] = params.get("cwd", os.getcwd())
        return reply

    def described(self):
        flags = ["waitingOnApproval"] if self.waiting else []
        status = {"type": "active", "activeFlags": flags} if self.turn else {"type": "idle"}
        return {"id": self.thread["id"], "status": status, "cwd": os.getcwd()}

    # Requests of the client.
    def handle(self, method, params):
        """The result, and what to do once it is written."""
        if method == "initialize":
            version = self.setup.get("version", VERSION)
            return {"userAgent": f"devbox/{version} (fake)", "codexHome": self.home,
                    "platformFamily": "unix", "platformOs": "linux"}, None
        if method == "account/read":
            signed_in = self.setup.get("signedIn", True)
            # As recorded: no account, and a provider that needs none.
            return {"account": None, "requiresOpenaiAuth": not signed_in}, None
        if method == "model/list":
            return {"data": self.setup.get("models", MODELS), "nextCursor": None}, None
        if method == "config/read":
            return {"config": {}, "origins": {}, "layers": self.setup.get("layers", [])}, None
        if method == "skills/list":
            folders = [{"cwd": cwd, "skills": [], "errors": []} for cwd in params["cwds"]]
            return {"data": folders}, None
        if method == "thread/start":
            thread = {"id": f"thread-{self.number()}", "turns": []}
            reply = self.open_thread(params, thread)
            started = {"method": "thread/started", "params": {"thread": self.described()}}
            return reply, lambda: self.send(started)
        if method == "thread/resume":
            wanted = params["threadId"]
            try:
                with open(self.path(wanted)) as file:
                    thread = json.load(file)
            except FileNotFoundError:
                raise Rpc(f"no rollout found for thread id {wanted}")
            self.hold(wanted)
            return self.open_thread(params, thread), None
        if not self.thread or params.get("threadId") != self.thread["id"]:
            raise Rpc(f"thread not found: {params.get('threadId')}")
        return self.in_thread(method, params)

    def in_thread(self, method, params):
        with self.lock:
            if method == "turn/start":
                return self.start_turn(params)
            if method == "turn/steer":
                turn = self.running(params.get("expectedTurnId"), "no active turn to steer")
                return {"turnId": turn["id"]}, lambda: self.said(turn, params)
            if method == "turn/interrupt":
                turn = self.running(params["turnId"], "no active turn to interrupt")
                return {}, turn["stop"].set
            if method == "thread/compact/start":
                if self.turn:
                    self.queued_compaction = True
                    return {}, None
                turn = self.new_turn()
                turn["compacting"] = True
                return {}, lambda: self.run(turn, self.compaction)
            if method == "thread/read":
                return {"thread": self.described()}, None
            if method == "thread/turns/list":
                turns = [{**turn, "items": [], "itemsView": "notLoaded"}
                         for turn in self.thread["turns"]]
                return self.page(turns, params, "desc"), None
            if method == "thread/items/list":
                wanted = params.get("turnId")
                entries = [entry for turn in self.thread["turns"]
                           if wanted in (None, turn["id"]) for entry in turn["items"]]
                return self.page(entries, params, "asc"), None
            if method == "thread/backgroundTerminals/list":
                data = [{"itemId": command.item, "processId": process,
                         "command": command.command, "cwd": os.getcwd()}
                        for process, command in self.commands.items()]
                return {"data": data, "nextCursor": None}, None
            if method == "thread/backgroundTerminals/terminate":
                command = self.commands.get(params["processId"])
                return {"terminated": command is not None}, command and command.kill
        raise Rpc(f"unknown method {method}", -32601)

    def page(self, entries, params, direction):
        if params.get("sortDirection", direction) == "desc":
            entries = entries[::-1]
        start = int(params.get("cursor") or 0)
        end = start + (params.get("limit") or 100)
        more = str(end) if end < len(entries) else None
        return {"data": entries[start:end], "nextCursor": more, "backwardsCursor": None}

    def running(self, turn, refusal):
        if not self.turn or self.turn["id"] != turn:
            raise Rpc(refusal)
        return self.turn

    # Turns.
    def new_turn(self):
        self.hold(self.thread["id"])
        turn = {"id": f"turn-{self.number()}", "status": "inProgress", "error": None, "items": []}
        self.thread["turns"].append(turn)
        self.turn = dict(turn, stop=threading.Event(), record=turn)
        self.save()
        return self.turn

    def start_turn(self, params):
        running = self.turn
        if running and running.get("compacting"):
            raise Rpc("failed to submit turn input: ActiveTurnNotSteerable "
                      "{ turn_kind: Compact }", -32603)
        changed = {key: params[key] for key in
                   ("model", "effort", "approvalPolicy", "approvalsReviewer") if key in params}
        if "sandboxPolicy" in params:
            changed["sandbox"] = params["sandboxPolicy"]
        if "permissions" in params:
            changed["activePermissionProfile"] = {"id": params["permissions"]}
        if "effort" in changed:
            changed["reasoningEffort"] = changed.pop("effort")
        # While a turn runs, the input joins it and the settings are for later turns.
        self.thread.update(changed)
        turn = running or self.new_turn()

        def begin():
            if running:
                self.said(turn, params)
            else:
                self.run(turn, lambda turn: self.act(turn, params))

        def after():
            if changed:
                said = self.settings()
                said["sandboxPolicy"] = self.thread["sandbox"]
                said["effort"] = self.thread["reasoningEffort"]
                self.note("thread/settings/updated", threadSettings=said)

        return {"turn": self.turn_of(turn, "inProgress")}, (after, begin)

    def turn_of(self, turn, status):
        return {"id": turn["id"], "items": [], "itemsView": "notLoaded", "status": status,
                "error": turn["record"]["error"]}

    def run(self, turn, work):
        def body():
            self.note("thread/status/changed", status={"type": "active", "activeFlags": []})
            self.note("turn/started", turn=self.turn_of(turn, "inProgress"))
            status = work(turn)
            with self.lock:
                turn["record"]["status"] = status
                self.turn = None
                self.save()
                compaction = self.queued_compaction
                self.queued_compaction = False
            self.note("thread/status/changed", status={"type": "idle"})
            ended = dict(self.turn_of(turn, status),
                         completedAt=self.setup.get("completedAt", int(time.time())))
            for _ in range(self.setup.get("completions", 1)):
                self.note("turn/completed", turn=ended)
            self.record({"completed": turn["id"]})
            # As recorded: the requests of an interrupted turn are closed after its end.
            for number in turn.pop("unresolved", []):
                self.note("serverRequest/resolved", requestId=number)
            if compaction:
                with self.lock:
                    following = self.new_turn()
                    following["compacting"] = True
                self.run(following, self.compaction)

        threading.Thread(target=body, daemon=True).start()

    def item(self, turn, item, done, keep=True):
        method = "item/completed" if done else "item/started"
        now = self.number()
        self.note(method, item=item, turnId=turn["id"],
                  **{"completedAtMs" if done else "startedAtMs": now})
        if done and keep:
            with self.lock:
                turn["record"]["items"].append({
                    "turnId": turn["id"], "item": item, "startedAtMs": now,
                    "completedAtMs": now})
                self.save()

    def said(self, turn, params):
        text = " ".join(part.get("text", "") for part in params["input"])
        item = {"type": "userMessage", "id": f"item-{self.number()}",
                "clientId": params.get("clientUserMessageId"),
                "content": [{"type": "text", "text": text, "text_elements": []}]}
        self.item(turn, item, False)
        self.item(turn, item, True)
        return text

    def answer(self, turn, text):
        item = {"type": "agentMessage", "id": f"item-{self.number()}", "text": ""}
        self.item(turn, item, False)
        self.note("item/agentMessage/delta", turnId=turn["id"], itemId=item["id"], delta=text)
        self.item(turn, dict(item, text=text), True)

    def compaction(self, turn):
        item = {"type": "contextCompaction", "id": f"item-{self.number()}"}
        self.item(turn, item, False)
        if turn["stop"].wait(0.05):
            return "interrupted"
        self.item(turn, item, True)
        return "completed"

    def ask(self, turn, method, params):
        """A request to the client. `None` when the turn was interrupted before the reply."""
        with self.lock:
            number = self.asked
            self.asked += 1
            reply = self.waiting[number] = {"ready": threading.Event()}
        params.update(threadId=self.thread["id"], turnId=turn["id"])
        self.send({"id": number, "method": method, "params": params})
        while not reply["ready"].wait(0.02) and not turn["stop"].is_set():
            pass
        with self.lock:
            del self.waiting[number]
        if "result" in reply:
            self.note("serverRequest/resolved", requestId=number)
        else:
            turn.setdefault("unresolved", []).append(number)
        return reply.get("result")

    def act(self, turn, params):
        text = self.said(turn, params)
        verb, _, rest = text.partition(": ")
        if verb == "run":
            return self.command(turn, rest)
        if verb == "patch":
            return self.patch(turn, rest)
        if text == "ask":
            question = {"id": "q1", "header": "Pick", "question": "Red or blue?",
                        "isOther": True, "isSecret": False,
                        "options": [{"label": "Red", "description": "r"},
                                    {"label": "Blue", "description": "b"}]}
            result = self.ask(turn, "item/tool/requestUserInput",
                              {"itemId": f"item-{self.number()}", "questions": [question]})
            if result is None:
                return "interrupted"
            self.answer(turn, "answered: " + json.dumps(result["answers"]))
        elif verb == "slow":
            if turn["stop"].wait(float(rest)):
                return "interrupted"
            self.answer(turn, "slept")
        elif verb == "hold":
            while not os.path.exists(rest):
                if turn["stop"].wait(0.02):
                    return "interrupted"
            self.answer(turn, "echo: " + text)
        elif verb == "fail":
            error = {"message": "failed as asked", "codexErrorInfo": rest}
            turn["record"]["error"] = error
            self.note("error", error=error, willRetry=False, turnId=turn["id"])
            return "failed"
        elif text == "compact":
            return self.compaction(turn)
        else:
            self.answer(turn, "echo: " + text)
        usage = {"totalTokens": 30, "inputTokens": 20, "cachedInputTokens": 0,
                 "cacheWriteInputTokens": 0, "outputTokens": 10, "reasoningOutputTokens": 0}
        self.note("thread/tokenUsage/updated", turnId=turn["id"],
                  tokenUsage={"total": usage, "last": usage, "modelContextWindow": 100000})
        return "completed"

    def approval(self, turn, method, params):
        """`None` to go on, else how the item and the turn end."""
        if self.thread["approvalPolicy"] == "never":
            return None
        result = self.ask(turn, method, params)
        decision = (result or {}).get("decision")
        if decision in ("accept", "acceptForSession"):
            return None
        if decision == "decline":
            return "completed"
        return "interrupted"

    def command(self, turn, command):
        item = {"type": "commandExecution", "id": f"item-{self.number()}", "command": command,
                "cwd": os.getcwd(), "processId": str(self.number()),
                "status": "inProgress", "aggregatedOutput": None, "exitCode": None}
        self.item(turn, item, False)
        ended = self.approval(turn, "item/commandExecution/requestApproval", {
            "kind": "command", "itemId": item["id"], "environmentId": "local",
            "reason": "the fake asks", "command": command, "cwd": os.getcwd(),
            "availableDecisions": ["accept", "acceptForSession", "cancel"]})
        if ended:
            self.item(turn, dict(item, status="declined"), True)
            return ended
        done = threading.Event()
        run = Command(self, turn, item, done)
        while not done.wait(0.02):
            if turn["stop"].is_set():
                # It runs on as a background terminal until it is terminated.
                return "interrupted"
        self.answer(turn, f"exit {run.process.returncode}")
        return "completed"

    def patch(self, turn, name):
        path = os.path.join(os.getcwd(), os.path.basename(name))
        item = {"type": "fileChange", "id": f"item-{self.number()}", "status": "inProgress",
                "changes": [{"path": path, "kind": {"type": "add"}, "diff": "fake\n"}]}
        self.item(turn, item, False)
        ended = self.approval(turn, "item/fileChange/requestApproval",
                              {"itemId": item["id"], "reason": None, "grantRoot": None})
        if ended:
            self.item(turn, dict(item, status="declined"), True)
            return ended
        with open(path, "w") as file:
            file.write("fake\n")
        self.item(turn, dict(item, status="completed"), True)
        return "completed"

    def serve(self):
        signal.signal(signal.SIGTERM, self.leave)
        self.record({"args": sys.argv[1:], "cwd": os.getcwd(), "env": sorted(os.environ)})
        for line in sys.stdin:
            message = json.loads(line)
            self.record({"line": message})
            method = message.get("method")
            if method is None:
                reply = self.waiting.get(message.get("id"))
                if reply:
                    reply["result"] = message.get("result")
                    reply["ready"].set()
                continue
            if "id" not in message:
                continue
            time.sleep(self.setup.get("delay", {}).get(method, 0))
            try:
                if method in self.setup.get("error", {}):
                    raise Rpc(self.setup["error"][method])
                result, then = self.handle(method, message.get("params") or {})
            except Rpc as error:
                self.send({"id": message["id"],
                           "error": {"code": error.code, "message": str(error)}})
                continue
            # A change of settings is told before the reply, the turn starts after it.
            if isinstance(then, tuple):
                then[0]()
                then = then[1]
            self.send({"id": message["id"], "result": result})
            if then:
                then()
        self.leave()


class Command:
    """A command that really runs, in its own group so that all of it can be ended."""

    def __init__(self, server, turn, item, done):
        self.server = server
        self.item = item["id"]
        self.command = item["command"]
        self.process = subprocess.Popen(
            ["/bin/sh", "-c", item["command"]], stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, start_new_session=True)
        server.commands[item["processId"]] = self
        threading.Thread(target=self.wait, args=(turn, item, done), daemon=True).start()

    def wait(self, turn, item, done):
        output = self.process.communicate()[0].decode(errors="replace")
        if output:
            self.server.note("item/commandExecution/outputDelta", turnId=turn["id"],
                             itemId=item["id"], delta=output)
        code = self.process.returncode
        with self.server.lock:
            self.server.commands.pop(item["processId"], None)
        self.server.item(turn, dict(item, aggregatedOutput=output, exitCode=code,
                                    status="completed" if code == 0 else "failed"), True)
        done.set()

    def kill(self):
        try:
            os.killpg(self.process.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass


def write_schema(folder):
    """Only the names of the methods, which is all Devbox reads."""
    setup = settings()
    if setup.get("schemaFails"):
        sys.exit(1)
    version = tuple(int(part) for part in setup.get("version", VERSION).split("."))
    newer = version > tuple(int(part) for part in VERSION.split("."))
    missing = setup.get("missing", []) if newer else []
    for name, methods in METHODS.items():
        one_of = [{"properties": {"method": {"enum": [method]}}}
                  for method in methods if method not in missing]
        with open(os.path.join(folder, name), "w") as file:
            json.dump({"oneOf": one_of}, file)


if __name__ == "__main__":
    words = sys.argv[1:]
    after = words[words.index("app-server") + 1:] if "app-server" in words else None
    if words == ["--version"]:
        print(f"codex-cli {settings().get('version', VERSION)}")
    elif after == []:
        if broken := settings().get("broken"):
            sys.exit(broken)
        Server().serve()
    elif after and after[0] == "generate-json-schema" and "--out" in after[:-1]:
        write_schema(after[after.index("--out") + 1])
    else:
        sys.exit("usage: fake-codex.py app-server | --version")
