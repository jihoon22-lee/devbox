"""The "model" of fake-acp.py: what the text of an instruction makes each of the two tools do.

    run: COMMAND        asks if it has to, runs it in the folder of the conversation and answers "ran"
    write: NAME         asks if it has to and writes a file with "fake"
    ask                 a question with two choices and a field for one's own words
    slow: SECONDS       tick0 tick1 ..., ten a second
    log: SECONDS        a line that is no message in the middle of an answer, then silence
    fail: NAME          the error of the provider: a name for OpenCode, a number for Antigravity
    later: SECONDS TEXT this long after the turn the tool starts one by itself, with TEXT
    bg: COMMAND         a command that outlives the turn; what it printed is the text of the tool's own turn
    stay: SECONDS       work that goes on without a turn: a subagent, or a schedule that wakes the tool
    /compact            compacts
    die                 the process ends, or the part of it that holds the conversation
    anything else       "echo: ..."
"""

import json
import os
import re
import signal
import threading
import time

from fake_talk import Command, Declined, Failed, Run, Stopped, Talk, new_id, words

COMPACTING = 0.5  # seconds: long enough to be stopped
EXITED = "The Antigravity process serving this session exited unexpectedly"


class OpenCodeTalk(Talk):
    ALLOW = [
        ("once", "allow_once", "Allow once"),
        ("always", "allow_always", "Always allow"),
        ("reject", "reject_once", "Reject"),
    ]
    CANCELLED = {"stopReason": "cancelled", "_meta": {}}
    QUESTION = ("Pick", "Which one?", {"bun": "fast", "npm": "slow"})
    asked = 0  # requests are numbered from 0 by the process

    def __init__(self, fake, id, folder):
        super().__init__(fake, id, folder)
        self.always = set()

    def prompt(self, request, text):
        if self.run and self.run.prompt is not None or self.waiting():
            said = f"Internal error: Session already has an active ACP prompt: {self.id}"
            self.fake.error(request, -32603, said, {"service": "session"})
            return
        if self.run:
            self.run.silent = True  # the run of the tool goes on unheard
        self.begin(Run(text, request))

    def steer(self, text):
        # Not recorded: a prompt that waits for a run of the tool, or a run that is being stopped.
        if self.run is None or self.run.stopped or self.waiting():
            return {"outcome": "promptRequired", "reason": "noRunningTurn"}
        self.run.more.append(text)
        self.keep(text)
        return {"outcome": "injected"}

    def cancel(self):
        """A run of its own hears it only while a prompt waits behind it."""
        if self.turn_away() or self.run and self.run.prompt is not None:
            self.halt("cancel")

    def shut(self, sign):
        """SIGTERM ends a prompt like a cancel. Nothing is said when the input is closed."""
        if sign != signal.SIGTERM:
            return
        self.turn_away()
        run = self.run
        if run and run.prompt is not None:
            self.halt("term")
            self.fake.changed.wait_for(lambda: self.run is not run, 1)

    def answer(self, run):
        try:
            if run.prompt is not None and self.keep(run.text):
                self.fake.folder.keep(self.id, title=run.text[:40])
                self.update("session_info_update", title=run.text[:40])
            if self.fake.script.get("signedOut"):
                self.on_fail("auth")
            self.act(run.text)
            while run.more:
                self.act(run.more.pop(0))
            self.finish(run, "end_turn")
        except Failed as failed:
            if run.prompt is not None:
                self.fake.error(run.prompt, *failed.args)
        except (Stopped, Declined):
            self.finish(run, "cancelled")

    def finish(self, run, reason):
        """The end of a run of the tool is not told."""
        if run.prompt is None:
            return
        reply = {**self.CANCELLED, "stopReason": reason}
        if run.calls and run.stopped != "term":
            self.update("usage_update", used=self.used, size=self.size(), cost={"amount": 0, "currency": "USD"})
            output = 20 * run.calls
            reply["usage"] = {"inputTokens": run.input, "outputTokens": output, "totalTokens": run.input + output}
        self.fake.result(run.prompt, reply)

    def size(self):
        return 100000 if self.fake.folder.conversations()[self.id]["model"] == "mock/m1" else 50000

    def message(self):
        self.message_id = new_id("msg")

    def chunk(self, text):
        if text:
            self.update("agent_message_chunk", messageId=self.message_id, content={"type": "text", "text": text})

    def counted(self):
        self.count += 1
        self.used = self.full()
        self.run.calls += 1
        self.run.input += 1000 + self.count

    go_on = Talk.say

    def taken_back(self, id):
        if self.run.stopped == "cancel":
            self.fake.notify("$/cancel_request", {"requestId": id})

    # Tools

    def tool(self, name, kind, title, given, places=(), first=None):
        """A call up to where it would ask."""
        self.counted()
        places = [{"path": path} for path in places]
        call = {"toolCallId": f"call_{self.count}_0", "kind": kind, "title": title, "locations": places,
                "rawInput": given}
        shown = {"locations": [], "rawInput": {}} if first is None else {"locations": places, "rawInput": first}
        self.update("tool_call", **{**call, **shown, "name": name, "title": name, "status": "pending"})
        self.update("tool_call_update", status="in_progress", **call)
        return call

    def done(self, call, metadata, *texts):
        self.update("tool_call_update", toolCallId=call["toolCallId"], status="completed", locations=call["locations"],
                    content=words(*texts), rawOutput={"metadata": metadata})

    def failed(self, call, error, **metadata):
        self.update("tool_call_update", status="failed", **call, content=words(error),
                    rawOutput={"metadata": metadata, "error": error})

    def effect(self, action, resource):
        """What the rules of OPENCODE_CONFIG_CONTENT say: the last one that matches."""
        config = json.loads(os.environ.get("OPENCODE_CONFIG_CONTENT", "{}"))
        agents = config.get("agents", {}).get("build", {})
        rules = agents.get("permissions", config.get("permissions", []))

        def matches(pattern, text):
            parts = (".*" if part == "*" else re.escape(part) for part in re.split(r"(\*)", pattern))
            return re.fullmatch("".join(parts), text, re.DOTALL)

        found = [rule["effect"] for rule in rules
                 if matches(rule["action"], action) and matches(rule["resource"], resource)]
        return found[-1] if found else "allow"

    def permit(self, action, resource, name, call, **shown):
        """Without a rule that says "ask" nobody is asked."""
        if self.effect(action, resource) != "ask" or (action, resource) in self.always:
            return
        options = [{"optionId": id, "kind": kind, "name": name} for id, kind, name in self.ALLOW]
        id, OpenCodeTalk.asked = OpenCodeTalk.asked, OpenCodeTalk.asked + 1
        about = {**call, "name": name, "status": "pending", **shown}
        try:
            result = self.request(id, "session/request_permission", toolCall=about, options=options)
            choice = (result or {}).get("outcome", {}).get("optionId")
            if choice not in ("once", "always"):
                raise Declined
        except (Stopped, Declined):
            self.failed(call, "The user declined this tool call")
            raise
        if choice == "always":
            self.always.add((action, resource))

    def shell(self, command, background=False):
        given = {"command": command, **({"background": True} if background else {}), "cwd": self.folder}
        call = self.tool("shell", "execute", command, given, [self.folder], {"cwd": self.folder})
        self.permit("shell", command, "shell", call)
        self.update("tool_call_update", status="in_progress", **call)
        shell = new_id("sh")
        if background:
            running = Command(self.fake, command, self.folder, lambda: self.ended(running))
            pid = running.process.pid
            self.done(call, {"status": "running", "truncated": False, "shellID": shell, "pid": pid},
                      f"Command moved to the background (shell ID: {shell}).\nPID: {pid}",
                      "You will be notified automatically when the command finishes.")
            return
        running = Command(self.fake, command, self.folder)
        try:
            self.until(lambda: running.code is not None)
        except Stopped:
            running.kill()
            if self.run.stopped == "term":
                self.failed(call, "Cancelled", shellID=shell)
            else:
                said = f"Command interrupted by the user (shell ID: {shell})."
                self.failed(call, said, shellID=shell, interrupted=True, truncated=False, notice=said)
            raise
        self.done(call, {"status": "completed", "truncated": False, "exit": running.code},
                  running.printed() or f"(no output, exit code {running.code})")

    def on_write(self, name):
        path, old = self.place(name)
        call = self.tool("write", "edit", "write", {"path": name, "content": "fake\n"}, [path])
        diff = {"type": "diff", "path": path, "oldText": old, "newText": "fake\n"}
        self.permit("edit", name, "write", call, title=name, content=[diff])
        with open(path, "w", encoding="utf-8") as file:
            file.write("fake\n")
        said = "Created" if old is None else "Wrote"
        self.done(call, {"truncated": False}, f"{said} file successfully: {name}")
        self.say("written")

    def on_ask(self):
        header, question, choices = self.QUESTION
        listed = [{"label": name, "description": about} for name, about in choices.items()]
        asked = {"question": question, "header": header, "options": listed}
        call = self.tool("question", "other", "question", {"questions": [asked]})
        choices = [{"const": name, "title": name, "description": about} for name, about in choices.items()]
        form = {"type": "object", "required": [], "properties": {
            "q0": {"type": "string", "title": header, "description": question, "oneOf": choices},
            "q0_custom": {"type": "string", "title": f"{header} (other)", "description": "Type your own answer"},
        }}
        id, OpenCodeTalk.asked = OpenCodeTalk.asked, OpenCodeTalk.asked + 1
        try:
            result = self.request(id, "elicitation/create", mode="form", toolCallId=call["toolCallId"],
                                  message="Questions", requestedSchema=form) or {}
            if result.get("action") != "accept":
                raise Declined
        except (Stopped, Declined):
            self.failed(call, "The user dismissed this question")
            raise
        content = result["content"]
        said = ", ".join(content.values())
        self.done(call, {"answers": [list(content.values())], "truncated": False},
                  f'User has answered your questions: "{question}"="{said}".')
        self.go_on("answered: " + json.dumps(content, ensure_ascii=False, sort_keys=True))

    def on_fail(self, name):
        if name == "auth":
            raise Failed(-32000, "Authentication required: provider authentication required", {})
        said = "You exceeded your current quota, please check your plan and billing details."
        said = said if name == "quota" else f"The provider said {name}"
        raise Failed(-32603, f"Internal error: {said}",
                     {"service": "session", "errorName": f"provider.{name}", "status": 429})

    def on_die(self):
        self.fake.end(1)

    def on_compact(self):
        """Its lines go only to a client that knows them."""
        told = "compaction" in (self.fake.announced.get("session") or {})
        id = new_id("msg")

        def tell(kind, **fields):
            if told:
                self.update(kind, compactionId=id, **fields)

        tell("compaction_update", status="in_progress")
        try:
            self.pause(COMPACTING)
        except Stopped:
            tell("compaction_update", status="cancelled", summary=None)
            raise
        for piece in ("## Objective\n", "- fake\n"):
            tell("compaction_summary_chunk", content={"type": "text", "text": piece})
        summary = [{"type": "text", "text": "## Objective\n- fake\n"}]
        tell("compaction_update", status="completed", summary=summary)

    # Subagents

    def on_stay(self, seconds):
        child = new_id("ses")
        given = {"agent": "general", "description": "child task", "prompt": f"slow: {seconds}"}
        call = self.tool("subagent", "think", "subagent", given)
        self.subagents[child] = "created"
        self.child(child, "status", status="created")
        self.update("tool_call_update", status="in_progress", **call)
        self.done(call, {"sessionID": child, "status": "running", "truncated": False},
                  f"The subagent is working in the background (sessionID: {child}).")
        self.subagents[child] = "running"
        self.child(child, "status", status="running")
        ticks = round(float(seconds) * 10)
        threading.Thread(target=self.tick, args=(child, ticks), daemon=True).start()
        self.go_on("started")

    def child(self, id, type, **fields):
        """Of a closed conversation nothing is told, though its subagents go on."""
        if not self.closed:
            self.fake.notify("opencode/session/child_update", {
                "rootSessionId": self.id, "childSessionId": id, "parentSessionId": self.id,
                "depth": 1, "title": "child task", "type": type, **fields,
            })

    def tick(self, child, ticks):
        about = {"id": child, "parentID": self.id, "depth": 1, "title": "child task"}
        message = new_id("msg")
        for n in range(ticks):
            time.sleep(0.1)
            with self.fake.changed:
                if child not in self.subagents:
                    return
                self.child(child, "update", update={
                    "sessionUpdate": "agent_message_chunk", "messageId": message,
                    "content": {"type": "text", "text": f"tick{n} "}, "_meta": {"opencode/child-session": about},
                })
        with self.fake.changed:
            if self.subagents.pop(child, None):
                self.child(child, "status", status="completed")
                self.begin(Run("the subagent is done"))

    def close_subagent(self, child):
        del self.subagents[child]
        self.child(child, "status", status="interrupted")
        self.begin(Run("the subagent was stopped"))


class AntigravityTalk(Talk):
    SIZE = 1048576
    QUESTION = ("Which one?", ["bun", "npm"])
    asked = 1  # the first request of the process is number 2

    def __init__(self, fake, id, folder):
        super().__init__(fake, id, folder)
        self.step = -1
        self.lead = ""  # what sets a message apart from the text right before it
        self.spoken = False  # the model has begun a message that is not counted yet
        self.lasting = []  # the schedules and commands that are open: the call, and the command

    def prompt(self, request, text):
        run = self.run
        if run is None or run.stopped:
            self.begin(Run(text, request))
            return
        if not run.own and run.asking:
            said = "the running prompt is waiting for a permission or question answer; answer it or send session/cancel"
            said = f"Can't add this prompt to session {self.id}: {said}, then send this prompt again"
            self.fake.error(request, -32603, said)
            return
        self.keep(text)
        run.more.append(text)
        # The earlier prompt is over at once, and the work goes on for this one. So never more than one of them is open.
        # Not recorded: two prompts in a run of the tool.
        self.reply(run, "end_turn")
        run.prompt = request

    def cancel(self):
        """Ends the run, whoever started it, and all that would outlive it."""
        self.turn_away()
        if self.run:
            self.halt("cancel")
        else:
            self.end_schedules(short=True)
            self.end_commands(short=True)

    def end_schedules(self, short):
        self.end_lasting([lasts for lasts in self.lasting if lasts[1] is None], short)

    def end_commands(self, short):
        self.end_lasting([lasts for lasts in self.lasting if lasts[1]], short)

    def end_lasting(self, all, short):
        """Tells of each that it is over, at rest with a short line before the whole one."""
        for lasts in all:
            call, command = lasts
            self.lasting.remove(lasts)
            if short:
                about = {name: call[name] for name in ("toolCallId", "name", "title")}
                self.fake.update(self.id, "tool_call_update", {**about, "status": "failed"})
            if command:
                command.kill()
            end = self.killed() if command else {"status": "completed"}
            self.fake.update(self.id, "tool_call_update", {**call, **end})

    def killed(self):
        said = "Command was terminated by signal or canceled.\n\nNo output from the command."
        return {"status": "failed", "rawOutput": {"output": said, "exit_code": -1}, "content": words(said)}

    def shut(self, _):
        """Whoever waits for an answer hears that the process is gone."""
        for run in [self.run, *self.queue]:
            if run and run.prompt is not None:
                self.fake.error(run.prompt, -32603, EXITED)

    def answer(self, run):
        self.lead = "\n\n" if run.own else ""
        self.spoken = False
        first = not run.own and self.keep(run.text)
        try:
            self.act(run.text)
            while run.more:
                if run.own:  # the run of the tool is over, and the turn of the user begins
                    run.own, run.calls, run.input = False, 0, 0
                self.act(run.more.pop(0))
            self.reply(run, "end_turn")
        except Stopped:
            self.end_schedules(short=run.own)
            if self.spoken:
                self.counted()
            self.end_commands(short=run.own)
            self.reply(run, "cancelled")
        if first and not self.dead:
            self.fake.folder.keep(self.id, title=run.text[:40])
            self.fake.update(self.id, "session_info_update", {"title": run.text[:40]})

    def reply(self, run, reason):
        """To the prompt that is open, if any, with what was counted since the last reply."""
        if run.prompt is not None:
            usage = {"usage": self.usage(run)} if run.calls and not run.own else {}
            self.fake.result(run.prompt, {"stopReason": reason, **usage})
        run.prompt, run.calls, run.input = None, 0, 0

    def usage(self, run):
        output = 20 * run.calls
        return {"inputTokens": run.input, "outputTokens": output, "cachedReadTokens": 0, "cachedWriteTokens": 0,
                "thoughtTokens": 0, "totalTokens": run.input + output}

    def message(self):
        self.step += 2
        self.message_id = f"step-{self.step}"

    def chunk(self, text):
        if text:
            content = {"type": "text", "text": self.lead + text}
            self.update("agent_message_chunk", content=content, messageId=self.message_id)
            self.lead, self.spoken = "", True

    def counted(self, compacting=False):
        """A call of the model. In a run of the tool it says no more than how full the context is."""
        self.count += 1
        self.run.calls += 1
        self.run.input += 1000 + self.count
        self.used = self.used if compacting else self.full()
        ours = {"_meta": {"antigravity": {"turnUsage": self.usage(self.run)}}} if not self.run.own else {}
        self.update("usage_update", used=self.used, size=self.SIZE, **ours)
        self.lead, self.spoken = "\n\n", False

    def go_on(self, text):
        """After a tool. What was said meanwhile is answered instead."""
        if not self.run.more:
            self.say(text)

    def taken_back(self, _):
        """Nothing is said of a request that is over."""

    # Tools

    def tool(self, name, kind, title, given, places=None, status="in_progress"):
        self.counted()
        self.lead = ""
        call = {"toolCallId": new_id(), "name": name, "args": given, "kind": kind, "title": title, "rawInput": given}
        if places:
            call["locations"] = [{"path": path} for path in places]
        self.update("tool_call", **{**call, "status": status})
        return call

    def ask(self, method, **params):
        AntigravityTalk.asked += 1
        return self.request(f"jetski-acp-front:{AntigravityTalk.asked}", method, **params)

    def permit(self, call, **shown):
        """Always asks, unless the command that started the fake says otherwise."""
        if self.fake.skips:
            return
        self.update("tool_call_update", **{**call, "status": "pending"})
        about = {"sessionUpdate": "tool_call", **call, "status": "pending", **shown}
        options = [{"optionId": "allow", "name": "Allow", "kind": "allow_once"},
                   {"optionId": "deny", "name": "Deny", "kind": "reject_once"}]
        try:
            result = self.ask("session/request_permission", toolCall=about, options=options)
            if (result or {}).get("outcome", {}).get("optionId") != "allow":
                raise Declined
        except (Stopped, Declined):
            self.update("tool_call_update", **{**call, "status": "in_progress"})
            self.update("tool_call_update", **{**call, "status": "failed"}, rawOutput={"output": ""}, content=words(""))
            raise
        self.update("tool_call_update", **{**call, "status": "in_progress"})

    def act(self, text):
        """What was turned down or failed ends the turn as if all had been done."""
        try:
            super().act(text)
        except (Declined, Failed):
            self.spoken = False

    def shell(self, command, background=False):
        given = {"CommandLine": command, "WaitMsBeforeAsync": 10000, "toolSummary": "fake"}
        if background:
            given.update(IsDaemon=True, WaitMsBeforeAsync=500)
        call = self.tool("run_command", "execute", command, given)
        self.permit(call)
        if background:
            def ended():
                if lasts in self.lasting:
                    self.lasting.remove(lasts)
                    over = self.ran(running, f"Duration: {running.seconds}s\n")
                    self.fake.update(self.id, "tool_call_update", {**call, **over})
                    self.ended(running)

            running = Command(self.fake, command, self.folder, ended)
            lasts = (call, running)
            self.lasting.append(lasts)
            return
        running = Command(self.fake, command, self.folder)
        try:
            self.until(lambda: running.code is not None)
        except Stopped:
            running.kill()
            self.update("tool_call_update", **{**call, **self.killed()})
            raise
        self.update("tool_call_update", **{**call, **self.ran(running)})

    def ran(self, command, before=""):
        output = command.printed()
        said = f"Command output:\n{output}" if output else "No output from the command."
        said = f"{before}Command exited with code {command.code}.\n\n{said}"
        return {"status": "completed", "rawOutput": {"output": said, "exit_code": command.code}, "content": words(said)}

    def on_write(self, name):
        path, old = self.place(name)
        given = {"Path": path, "Content": "fake\n", "Overwrite": old is not None}
        call = self.tool("write_file", "edit", f"File {name}", given, [path])
        diff = {"type": "diff", "path": path, "newText": "fake\n"}
        if self.fake.folder.conversations()[self.id]["mode"] != "accept-edits":
            self.permit(call, content=[diff])  # not told: what the file held
        with open(path, "w", encoding="utf-8") as file:
            file.write("fake\n")
        diff = {**diff, **({} if old is None else {"oldText": old})}
        self.update("tool_call_update", **{**call, "status": "completed"}, rawOutput={}, content=[diff])
        self.go_on("written")

    def on_ask(self):
        """Also without an answer the turn goes on."""
        question, names = self.QUESTION
        given = {"questions": [{"question": question, "options": names}]}
        call = self.tool("ask_question", "other", "Run ask_question", given, status="pending")
        choices = [{"const": str(number), "title": name} for number, name in enumerate(names, 1)]
        form = {"type": "object", "properties": {
            "q1": {"type": "string", "title": question, "oneOf": choices},
            "q1_other": {"type": "string", "title": "Other",
                         "description": f"Optional free-form answer to: {question}"},
        }}
        try:
            result = self.ask("elicitation/create", toolCallId=call["toolCallId"], mode="form",
                              message="The agent has a question.", requestedSchema=form) or {}
        except Stopped:
            self.update("tool_call_update", **{**call, "status": "failed"})
            raise
        self.update("tool_call_update", **{**call, "status": "in_progress"})
        self.update("tool_call_update", **{**call, "status": "completed"})
        content = result.get("content") if result.get("action") == "accept" else None
        self.go_on("answered: " + json.dumps(content, ensure_ascii=False, sort_keys=True))

    def on_fail(self, number):
        status = {"401": "UNAUTHENTICATED", "429": "RESOURCE_EXHAUSTED"}.get(number, "INTERNAL")
        self.message()
        self.chunk(f"\n⚠ agent executor error: generating and executing: Error {number}, Message: fake {number}, "
                   f"Status: {status}, Details: []\n")
        raise Failed

    def on_die(self):
        """The process that holds the conversation is gone, and the one that is spoken with goes on."""
        for command in self.fake.commands:
            command.kill()
        self.lasting.clear()
        self.dead = True
        self.shut(None)
        self.run.prompt = None
        self.run.more.clear()
        self.queue.clear()

    def on_compact(self):
        """Nothing is told before its end."""
        self.pause(COMPACTING)
        self.counted(compacting=True)

    def on_stay(self, seconds):
        given = {"CronExpression": "* * * * *", "IsDaemon": True, "Prompt": "woken"}
        call = self.tool("schedule", "other", "Run schedule", given)
        lasts = (call, None)
        self.lasting.append(lasts)

        def wake():
            time.sleep(float(seconds))
            with self.fake.changed:
                if lasts in self.lasting:
                    self.begin(Run(given["Prompt"]))

        threading.Thread(target=wake, daemon=True).start()
        self.go_on("started")
