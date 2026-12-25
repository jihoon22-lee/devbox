"""What the scripted Claude Code of fake-claude.py does with an instruction: the turns, the calls and the work in the
background. The lock, the pipe and the state are the ones of `Fake`; nothing here is run by itself."""

import datetime
import json
import os
import re
import signal
import subprocess
import threading
import time
import uuid

WORDS = ("run", "background", "agent", "ask", "plan", "slow", "fail")
PLAN = "# Plan\n1. do it\n2. check"
REJECTED = "The user doesn't want to proceed with this tool use."
AUTO_MODE = "Auto mode is unavailable: its safety check does not run for this session, so Bash was not run."
CLOSED = "Tool permission request failed: Error: stream closed before response received"
QUESTIONS = [
    {"question": "Which database should we use?", "header": "Database", "multiSelect": False,
     "options": [{"label": "SQLite", "description": "file"}, {"label": "Postgres", "description": "server"}]},
    {"question": "Which features do you want?", "header": "Features", "multiSelect": True,
     "options": [{"label": "Auth", "description": "a"}, {"label": "Logs", "description": "l"}]},
]
FAILURES = {400: "invalid_request", 401: "authentication_failed", 429: "rate_limit", 529: "server_error"}
USAGE = {"input_tokens": 1000, "cache_creation_input_tokens": 200, "cache_read_input_tokens": 300}
BY_USER = {"decision": "accept", "source": "user_temporary"}
BY_MODE = {"decision": "accept", "source": "config", "reason_type": "mode"}
BY_RULE = {"decision": "accept", "source": "config", "reason_type": "subcommandResults"}


class Stopped(Exception):
    """The user stopped the turn or the agent; the text is the reason the tool gives."""


class Failed(Exception):
    """The service refused: status, words."""


def now():
    return datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%S.%f")[:-3] + "Z"


def new_id(prefix=""):
    return prefix + uuid.uuid4().hex[:16] if prefix else str(uuid.uuid4())


def kill(process):
    try:
        os.killpg(process.pid, signal.SIGKILL)
    except ProcessLookupError:
        pass


class Turn:
    def __init__(self, given=None, run=None):
        self.given, self.run = given, run  # our instruction, or the ended work the tool answers by itself
        self.ids = [given["uuid"]] if given else []
        self.stopped = self.named = False  # named: a message of the model has told our instruction
        self.messages = self.output = 0
        self.last, self.denials = "", []

    def ours(self, *names):
        values = {"user_message_uuid": self.ids[0], "user_message_uuids": list(self.ids)} if self.ids else {}
        return {name: values[name] for name in names if name in values}


class Model:
    def start(self, command, output):
        process = subprocess.Popen(["bash", "-c", command], stdin=subprocess.DEVNULL, stdout=output,
                                   stderr=subprocess.STDOUT, start_new_session=True)
        self.processes.append(process)
        return process

    def take(self, turn):
        text = turn.given["text"] if turn.given else "the work in the background is over"
        if turn.given:
            self.accept(turn, turn.given)
        if text.split(" ")[0] == "/compact":
            return self.compact(turn, text)
        self.init(turn)
        try:
            self.play(turn, text)
            self.result(turn, "success", terminal_reason="completed", result=turn.last)
        except Failed as failure:
            code, words = failure.args
            self.result(turn, "success", True, terminal_reason="api_error", api_error_status=code, result=words)
        except Stopped as reason:
            tail = " for tool use" if str(reason) == "aborted_tools" else ""
            self.say_user([{"type": "text", "text": f"[Request interrupted by user{tail}]"}])
            self.result(turn, "error_during_execution", True, terminal_reason=str(reason), errors=["stopped"])

    def accept(self, turn, given):
        """`started` comes before the line in the history: a kill in between leaves none."""
        self.lifecycle(given["uuid"], "started")
        self.die("started")
        content = [{"type": "text", "text": given["text"]}]
        if given["uuid"] == turn.ids[0]:
            self.keep("user", given["uuid"], message={"role": "user", "content": content}, promptSource="sdk")
        else:
            waited = {"type": "queued_command", "prompt": content, "source_uuid": given["uuid"]}
            self.keep("attachment", new_id(), attachment=waited)
        self.die("history")

    def die(self, moment):
        if self.script.get("dieAfter") == moment:
            os.kill(os.getpid(), signal.SIGKILL)

    def keep(self, kind, own, **fields):
        os.makedirs(os.path.dirname(self.history), exist_ok=True)
        line = {"type": kind, **fields, "uuid": own, "timestamp": now(), "cwd": os.getcwd(),
                "sessionId": self.session, "version": self.version}
        with open(self.history, "ab", 0) as file:
            file.write((json.dumps(line, ensure_ascii=False) + "\n").encode())

    def init(self, turn):
        self.system("init", cwd=os.getcwd(), tools=["Task", "Bash"], model=self.resolved(), permissionMode=self.mode,
                    claude_code_version=self.version, **turn.ours("user_message_uuids"))

    def play(self, turn, text):
        word, colon, rest = text.partition(":")
        if word in WORDS and (colon or text in ("ask", "plan")):
            getattr(self, f"do_{word}")(turn, rest.strip())
        else:
            self.message(turn, {"type": "text"}, [f"echo: {text}"])

    def absorb(self, turn):
        """What was sent into the running turn is taken right after a call, before the model goes on."""
        while True:
            with self.changed:
                given = next((given for given in self.queue if not given["later"]), None)
                if not given:
                    return
                self.queue.remove(given)
                turn.ids.append(given["uuid"])
            self.accept(turn, given)
            self.play(turn, given["text"])
            self.lifecycle(given["uuid"], "completed")

    def result(self, turn, subtype, is_error=False, **fields):
        with self.changed:
            self.output += turn.output
            fresh, self.told_output = self.output - self.told_output, self.output
            self.failed = is_error
            if turn.run:
                fields["origin"] = {"kind": "task-notification", "producer": "session-task", "runId": turn.run}
            self.say("result", subtype=subtype, is_error=is_error, num_turns=turn.messages, **fields,
                     **turn.ours("user_message_uuid", "user_message_uuids"), permission_denials=turn.denials,
                     usage={**USAGE, "output_tokens": turn.output}, modelUsage=self.usage(self.output),
                     model_usage_since_last_result=self.usage(fresh), result_index=self.results)
            self.results += 1
            self.changed.notify_all()

    def usage(self, output):
        calls = output // 40
        used = {"inputTokens": 1000 * calls, "outputTokens": output, "cacheReadInputTokens": 300 * calls,
                "cacheCreationInputTokens": 200 * calls, "contextWindow": 1000000}
        return {self.resolved(): used} if calls else {}

    # What the model says

    def message(self, turn, block, pieces, pause=0):
        """One message of the model: its stream and, before the end of the block, the whole of it."""
        if turn.stopped:
            raise Stopped("aborted_tools")
        text = block["type"] == "text"
        self.system("status", status="requesting", **turn.ours("user_message_uuids"))
        message = {"id": new_id("msg_"), "type": "message", "role": "assistant", "model": self.resolved(),
                   "content": [], "stop_reason": None, "usage": {**USAGE, "output_tokens": 1}}
        first = {} if turn.named else turn.ours("user_message_uuid", "user_message_uuids")
        turn.named, turn.messages, turn.output = True, turn.messages + 1, turn.output + 40
        self.stream(message, {"type": "message_start", "message": message}, **first)
        opened = {**block, "text": ""} if text else {**block, "input": {}}
        self.stream(message, {"type": "content_block_start", "index": 0, "content_block": opened})
        said = ""
        for piece in pieces:
            if turn.stopped:
                break
            said += piece
            kind, name = ("text_delta", "text") if text else ("input_json_delta", "partial_json")
            self.stream(message, {"type": "content_block_delta", "index": 0, "delta": {"type": kind, name: piece}})
            with self.changed:
                self.changed.wait_for(lambda: turn.stopped, pause)
        whole = {**message, "content": [{**block, "text": said} if text else block]}
        cut = {"aborted": True} if turn.stopped else {}
        own = self.say("assistant", message=whole, parent_tool_use_id=None, **first, **cut)
        stop = "end_turn" if text else "tool_use"
        self.keep("assistant", own, message={**whole, "stop_reason": None if cut else stop})
        self.stream(message, {"type": "content_block_stop", "index": 0})
        self.stream(message, {"type": "message_delta", "delta": {"stop_reason": stop}, "usage": {"output_tokens": 40}})
        lost = {"abandoned_blocks": {"api_message_id": message["id"], "from_block_index": 1}} if cut else {}
        self.stream(message, {"type": "message_stop"}, **lost)
        if cut:
            raise Stopped("aborted_streaming")
        turn.last = said if text else ""

    def stream(self, message, event, **more):
        if "--include-partial-messages" in self.given:
            self.say("stream_event", event=event, parent_tool_use_id=None, api_message_id=message["id"], **more)

    def call(self, turn, name, given):
        call = new_id("toolu_")
        self.message(turn, {"type": "tool_use", "id": call, "name": name, "input": given}, [json.dumps(given)])
        return call

    def say_user(self, content, below=None, **more):
        """`below`: what the lines of an agent in the background carry."""
        fields = {"parent_tool_use_id": None, **(below or {})}
        self.say("user", message={"role": "user", "content": content}, **fields, **more)

    def done(self, call, words, told=None, below=None, **meta):
        """The result of a call; without `told` an error. Below an agent a call that worked does not tell its form."""
        block = {"type": "tool_result", "tool_use_id": call, "content": words, "is_error": not told}
        more = {} if told and below else {"tool_use_result": told or f"Error: {words}"}
        self.say_user([block], below, tool_result_meta=[{"id": call, **meta}], **more)

    # Permissions

    def allowed(self, turn, call, given, below=None):
        """How the command was allowed. Otherwise its refusal is told and the answer is None."""
        command = given["command"]
        if self.mode == "bypassPermissions":
            return BY_MODE
        if any(rule["toolName"] == "Bash" and self.covers(rule["ruleContent"], command) for rule in self.rules):
            return BY_RULE
        if self.mode == "plan" and self.auto_in_plan:
            decision = {"decision": "reject", "source": "config"}
            return self.done(call, AUTO_MODE, None, below, permission_decision=decision)
        wide = f"{command.split(' ')[0]} *"  # like the tool: it proposes more than was asked
        rule = {"type": "addRules", "rules": [{"toolName": "Bash", "ruleContent": wide}], "behavior": "allow",
                "destination": "localSettings"}
        more = {"description": "test command", "permission_suggestions": [rule], "decision_reason_type": "other",
                "decision_reason": "This command requires approval"}
        return self.ask(turn, call, "Bash", given, below, **more) and BY_USER

    def covers(self, rule, command):
        return re.fullmatch(".*".join(map(re.escape, rule.split("*"))), command, re.DOTALL)

    def ask(self, turn, call, name, given, below=None, **more):
        """The answer that allows it. Otherwise the refusal is told and the answer is None."""
        with self.changed:
            asked = {"subtype": "can_use_tool", "tool_name": name, "display_name": name, "input": given,
                     "tool_use_id": call}
            if below:
                asked["agent_id"] = below["agent_id"]
            request, entry = new_id(), {"answer": None}
            entry["message"] = {"type": "control_request", "request_id": request, "request": {**asked, **more}}
            if not self.eof and self.given.get("--permission-prompt-tool") == "stdio":
                self.requests[request] = entry
                self.write(entry["message"])
                self.changed.wait_for(lambda: entry["answer"] or request not in self.requests or self.eof)
                if request not in self.requests:
                    self.stopped_call(call, "stopped_before_run", below)
                del self.requests[request]
            answer = entry["answer"] or {"behavior": "deny", "message": CLOSED}
            if answer["behavior"] == "allow":
                for change in answer.get("updatedPermissions") or []:
                    self.rules += change["rules"]
                return answer
            if answer.get("interrupt"):
                turn.stopped = True
                self.stopped_call(call, "stopped_before_run", below)
            turn.denials.append({"tool_name": name, "tool_use_id": call, "tool_input": given})
            meta = {"permission_decision": {"decision": "reject", "source": "user_reject"}}
            self.done(call, answer["message"], None, below, non_execution_kind="permission-rule", **meta)

    def stopped_call(self, call, how, below=None):
        meta = {"stop_kind": "user-rejected"} if below else {"non_execution_kind": "user-rejected", "call_ended": how}
        self.done(call, REJECTED, None, below, **meta)
        raise Stopped("aborted_tools")

    def answered(self, response):
        with self.changed:
            entry = self.requests.get(response["request_id"])
            if entry and not entry["answer"]:  # a late or a second answer changes nothing
                entry["answer"] = response.get("response") or {"behavior": "deny", "message": response["error"]}
                self.changed.notify_all()

    # What the words of an instruction do

    def do_run(self, turn, command):
        given = {"command": command, "description": "test command"}
        ran = self.execute(turn, self.call(turn, "Bash", given), given)
        self.absorb(turn)
        self.message(turn, {"type": "text"}, ["done" if ran else "not done"])

    def execute(self, turn, call, given, below=None):
        by = self.allowed(turn, call, given, below)
        if not by:
            return False
        with self.changed:
            if turn.stopped or below and below["agent_id"] not in self.tasks:
                self.stopped_call(call, "stopped_before_run", below)
            process = self.start(given["command"], subprocess.PIPE)
            if below:  # kept with its agent: what ends the agent ends the command
                self.tasks[below["agent_id"]]["process"] = process
            else:
                self.running = (process, call)
        out = process.communicate()[0].decode("utf-8", "replace").rstrip("\n")
        with self.changed:
            self.running = self.running if below else None
            if turn.stopped or below and below["agent_id"] not in self.tasks:
                self.stopped_call(call, "stopped_during_run", below)
            if process.returncode:
                self.done(call, f"Exit code {process.returncode}\n{out}", None, below, permission_decision=by)
            else:
                told = {"stdout": out, "stderr": "", "interrupted": False}
                self.done(call, out or "(Bash completed with no output)", told, below, permission_decision=by)
        return True

    def do_ask(self, turn, _):
        call = self.call(turn, "AskUserQuestion", {"questions": QUESTIONS})
        answer = self.ask(turn, call, "AskUserQuestion", {"questions": QUESTIONS}, requires_user_interaction=True)
        words = "not done"
        if answer:
            self.done(call, "The user answered.", answer["updatedInput"], permission_decision=BY_USER)
            words = json.dumps(answer["updatedInput"]["answers"], ensure_ascii=False, sort_keys=True)
        self.message(turn, {"type": "text"}, [words])

    def do_plan(self, turn, _):
        given = {"plan": PLAN, "planFilePath": os.path.join(self.home, "plans", "fake.md")}
        call = self.call(turn, "ExitPlanMode", given)
        answer = self.ask(turn, call, "ExitPlanMode", given, requires_user_interaction=True)
        if answer:
            self.mode = self.before_plan
            self.tell_mode()
            told = {"plan": PLAN, "isAgent": False, "filePath": given["planFilePath"]}
            self.done(call, "User has approved your plan.", told, permission_decision=BY_USER)
        self.message(turn, {"type": "text"}, ["done" if answer else "not done"])

    def do_slow(self, turn, given):
        """`slow: <seconds> [<file>]`: until the file is there, after so many seconds at the latest."""
        seconds, _, file = given.partition(" ")
        chunks = (f"chunk{n} " for n in range(int(float(seconds) * 10)) if not (file and os.path.exists(file)))
        self.message(turn, {"type": "text"}, chunks, 0.1)

    def do_fail(self, turn, code):
        code = int(code)
        self.system("status", status="requesting", **turn.ours("user_message_uuids"))
        for attempt in (1, 2) if code != 400 else ():
            self.system("api_retry", attempt=attempt, max_retries=2, retry_delay_ms=10, error_status=code,
                        error=FAILURES[code])
            time.sleep(0.01)
        words = f"API Error: {code} scripted"
        self.synthetic(turn, words, is_api_error_message=True, api_error_status=code, error=FAILURES[code])
        raise Failed(code, words)

    def synthetic(self, turn, words, **more):
        message = {"id": new_id(), "type": "message", "role": "assistant", "model": "<synthetic>",
                   "content": [{"type": "text", "text": words}], "stop_reason": "stop_sequence"}
        first = turn.ours("user_message_uuid", "user_message_uuids") if "error" in more else {}
        self.say("assistant", message=message, parent_tool_use_id=None, **first, **more)

    def compact(self, turn, text):
        words = "" if self.results else "Error: No messages to compact"
        if words:
            ran = {"command": "compact", "args": text[len("/compact ") :]}
            self.synthetic(turn, words, local_command_source=words, local_command_run=ran)
        else:
            self.shrink(turn, "manual")
            turn.output = 40
        self.result(turn, "success", result=words, local_command="compact")

    def shrink(self, turn, trigger, seconds=0):
        self.system("status", status="compacting")
        with self.changed:
            self.changed.wait_for(lambda: turn.stopped, seconds)
        self.system("status", status=None, compact_result="success")
        self.init(turn)
        sizes = {"trigger": trigger, "pre_tokens": 17000, "post_tokens": 3000}
        self.system("compact_boundary", compact_metadata=sizes)
        self.say_user("This session is being continued.", isReplay=False, isSynthetic=True)

    # Work in the background

    def agents(self):
        return [task for task, entry in self.tasks.items() if entry["shown"]["task_type"] == "local_agent"]

    def tell_tasks(self):
        self.system("background_tasks_changed", tasks=[entry["shown"] for entry in self.tasks.values()])

    def begin_task(self, task, kind, description, call, process=None):
        with self.changed:
            shown = {"task_id": task, "run_id": f"run-{task}", "task_type": kind, "description": description}
            self.tasks[task] = {"shown": shown, "call": call, "process": process}
            self.tell_tasks()
            self.system("task_started", tool_use_id=call, is_backgrounded=True, **shown)

    def end_task(self, task, status, summary=None):
        with self.changed:
            entry = self.tasks.pop(task, None)
            if not entry:
                return
            if entry["process"]:
                kill(entry["process"])
            own = {"task_id": task, "run_id": f"run-{task}"}
            self.system("task_updated", patch={"status": status}, **own)
            told = {"status": "stopped" if status == "killed" else status,
                    "summary": summary or entry["shown"]["description"]}
            self.system("task_notification", tool_use_id=entry["call"], **told, **own)
            self.tell_tasks()
            if status != "killed":
                self.ended.append(f"run-{task}")
            self.changed.notify_all()

    def do_background(self, turn, command):
        given = {"command": command, "description": "test command", "run_in_background": True}
        call = self.call(turn, "Bash", given)
        by = self.allowed(turn, call, given)
        if by:
            self.detach(call, self.start(command, subprocess.DEVNULL), by)
        self.message(turn, {"type": "text"}, ["done" if by else "not done"])

    def detach(self, call, process, by):
        task = new_id("b")
        self.begin_task(task, "local_bash", "test command", call, process)
        told = {"stdout": "", "stderr": "", "interrupted": False, "backgroundTaskId": task}
        self.done(call, f"Command running in background with ID: {task}.", told, permission_decision=by)
        threading.Thread(target=self.watch, args=(task, process), daemon=True).start()

    def watch(self, task, process):
        code = process.wait()
        words = f'Background command "test command" completed (exit code {code})'
        self.end_task(task, "failed" if code else "completed", words)

    def do_agent(self, turn, command):
        given = {"description": "look around", "prompt": command, "subagent_type": "general-purpose"}
        call, task = self.call(turn, "Agent", given), new_id("a")
        self.begin_task(task, "local_agent", "look around", call)
        told = {"isAsync": True, "status": "async_launched", "agentId": task}
        self.done(call, "Async agent launched successfully.", told, permission_decision=BY_MODE)
        below = {"parent_tool_use_id": call, "agent_id": task}
        threading.Thread(target=self.agent, args=(below, command, self.results), daemon=True).start()
        self.message(turn, {"type": "text"}, ["done"])

    def agent(self, below, command, results):
        """It asks when the turn that started it is over."""
        with self.changed:
            self.changed.wait_for(lambda: self.results > results)
        turn, call = Turn(), new_id("toolu_")
        given = {"command": command, "description": "test command"}
        try:
            self.agent_says(below, {"type": "tool_use", "id": call, "name": "Bash", "input": given})
            words = "agent done" if self.execute(turn, call, given, below) else "agent not done"
            self.agent_says(below, {"type": "text", "text": words})
            self.end_task(below["agent_id"], "completed", words)
        except Stopped:
            self.say_user([{"type": "text", "text": "[Request interrupted by user for tool use]"}], below)
            self.end_task(below["agent_id"], "killed")

    def agent_says(self, below, block):
        message = {"id": new_id("msg_"), "type": "message", "role": "assistant", "model": self.resolved(),
                   "content": [block], "stop_reason": None}
        self.say("assistant", message=message, **below)
