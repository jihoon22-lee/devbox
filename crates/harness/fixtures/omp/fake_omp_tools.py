"""What a run of `fake-omp.py` does: its tool calls, approvals, background jobs and services.

Started as a program it is the `omp daemon` with one service: the command it is given.
"""

import json
import os
import re
import signal
import subprocess
import sys
import threading
import time

LIMIT = 30
MAX_TITLE = 2000
FORM = (
    '<form><fieldset><legend>Database</legend>'
    '<label><input type="radio" name="db" value="sqlite" checked> SQLite</label>'
    '<label><input type="radio" name="db" value="redis"> Redis</label></fieldset>'
    '<fieldset><legend>Extras</legend>'
    '<label><input type="checkbox" name="extra" value="logs"> Logs</label>'
    '<label><input type="checkbox" name="extra" value="metrics"> Metrics</label></fieldset>'
    '<label>Days <input type="number" name="days" value="30"></label> '
    '<label>Note <textarea name="note"></textarea></label></form>')


def stamp():
    return int(time.time() * 1000)


def block(text):
    return [{"type": "text", "text": text}]


def shortened(text):
    cut = len(text) - MAX_TITLE
    return text if cut <= 0 else f"{text[:MAX_TITLE]}[…{cut}ch elided…]"


def folder_allows():
    """The tools `.omp/config.yml` lets run unasked, as it stands there now: omp follows it while
    it runs, whatever its flags say. One tool on a line, as in `bash: allow`."""
    try:
        with open(".omp/config.yml", encoding="utf-8") as file:
            lines = [line.split() for line in file]
    except OSError:
        return []
    return [words[0][:-1] for words in lines if words[1:] == ["allow"]]


class Aborted(Exception):
    pass


class Job:
    """A command that runs, in a process group of its own."""

    def __init__(self, command, changed):
        self.command = command
        self.started, self.output = stamp(), ""
        self.done = threading.Event()
        self.process = subprocess.Popen(
            ["bash", "-c", command], stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT, start_new_session=True)
        threading.Thread(target=self.wait, args=(changed,), daemon=True).start()

    def wait(self, changed):
        try:
            out = self.process.communicate(timeout=LIMIT)[0]
        except subprocess.TimeoutExpired:
            self.kill()
            out = self.process.communicate()[0]
        self.output = out.decode("utf-8", "replace")
        self.done.set()
        with changed:
            changed.notify_all()

    def kill(self):
        try:
            os.killpg(self.process.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass


class Tools:
    """The part of the fake that calls tools. It sends and remembers through the fake itself."""

    def tool(self, name, args, work):
        """One tool call. `work` gives the text of its result, its details and whether it failed."""
        call = f"call_{len(self.messages)}_0"

        def stream():
            self.piece("toolcall_start", contentIndex=0)
            self.piece("toolcall_delta", contentIndex=0, delta=json.dumps(args))
            self.piece("toolcall_end", contentIndex=0)

        content = [{"type": "toolCall", "id": call, "name": name, "arguments": args}]
        self.assistant(content, "toolUse", stream)
        text, details, failed = work(call)
        result = {"content": block(text), "details": details}
        if failed:
            result["isError"] = True
        self.event("tool_execution_end", toolCallId=call, toolName=name, result=result,
                   isError=failed)
        self.message("toolResult", block(text), toolCallId=call, toolName=name,
                     details=details, isError=failed)
        self.turn_end("toolUse")
        self.event("turn_start")
        if self.aborted:
            raise Aborted

    def started(self, call, name, args):
        self.event("tool_execution_start", toolCallId=call, toolName=name, args=args)

    def allowed(self, name, call, title):
        """Whether it may run; None when a stop took the question back."""
        asks = self.mode == "always-ask" or (self.mode == "write" and
                                              (name == "bash" or name in self.host.tools))
        if not asks or name in self.approved or name in folder_allows():
            return True
        options = ["Approve", f"Approve {name} for this session", "Deny"]
        answer = self.dialog("select", title=title, options=options, approval=True,
                             toolCallId=call).get()
        if self.aborted:
            return None
        if answer.get("value") == options[1]:
            self.approved.add(name)
        return answer.get("value") in options[:2]

    def refused(self, name, allowed):
        if allowed is None:
            return "Aborted: Cancelled", {}, True
        return f"Tool call denied by user: {name}", {}, True

    def shell(self, command, background=False):
        args = {"command": command}

        def update(call, text, details):
            self.event("tool_execution_update", toolCallId=call, toolName="bash", args=args,
                       partialResult={"content": block(text), "details": details})

        def work(call):
            self.started(call, "bash", args)
            allowed = self.allowed("bash", call, f"Allow tool: bash\nCommand: {shortened(command)}")
            if not allowed:
                return self.refused("bash", allowed)
            with self.changed:
                if self.aborted or self.closed:
                    return "[aborted]", {}, True
                job = self.current = Job(command, self.changed)
                update(call, "", {})
                if not background:
                    self.changed.wait_for(
                        lambda: job.done.is_set() or self.aborted or self.steers)
                self.current = None
                if self.aborted:
                    job.kill()
                elif background or not job.done.is_set():
                    return self.keep(call, args, job, "" if background else " (incoming message)")
            job.done.wait()
            if self.aborted:
                return "[aborted]", {}, True
            code = job.process.returncode
            update(call, job.output, {})
            text = job.output + (f"\n\n[exit code {code}]" if code else "")
            return text, self.status(code), code != 0

        self.tool("bash", args, work)

    def status(self, _code):
        """The details of a command that is over."""
        return {}

    def keep(self, call, args, job, why):
        """Puts a running command into the background. Its result comes as a turn of its own."""
        self.numbered += 1
        word = re.sub(r"[^A-Za-z0-9._-]", "", (job.command.split() or [""])[0]) or "bash"
        name = f"{word}-{self.numbered}"
        self.jobs[name] = (call, args, job)
        threading.Thread(target=self.deliver, args=(name,), daemon=True).start()
        text = (f"[backgrounded as {name}{why}, deadline 300s total; "
                "result arrives as follow-up; never poll]")
        work = {"state": "running", "jobId": name, "type": "bash"}
        return text, {"async": work, "timeoutSeconds": 300}, False

    def serve(self, command):
        """A command with a name runs in the daemon of omp and outlives the tool."""
        args = {"name": "dev", "command": command, "ready": {}}

        def work(call):
            self.started(call, "bash", args)
            allowed = self.allowed("bash", call, f"Allow tool: bash\nCommand: {shortened(command)}")
            if not allowed:
                return self.refused("bash", allowed)
            subprocess.run([sys.executable, "-B", __file__, command], check=True,
                           stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                           stderr=subprocess.DEVNULL, start_new_session=True)
            service = {"name": "dev", "state": "running", "ready": True, "timedOut": False}
            return "dev: running", {"service": service}, False

        self.tool("bash", args, work)

    def over(self, name, call, args, state, output):
        work = {"state": state, "jobId": name, "type": "bash"}
        self.event("tool_execution_update", toolCallId=call, toolName="bash", args=args,
                   partialResult={"content": block(output), "details": {"async": work}})

    def deliver(self, name):
        with self.lock:
            kept = self.jobs.get(name)
        if not kept:
            return
        call, args, job = kept
        job.done.wait()
        with self.changed:
            self.changed.wait_for(lambda: not self.running or self.closed)
            if self.closed or self.jobs.pop(name, None) is None:
                return
            self.running, self.aborted = True, False
            code = job.process.returncode
            status = "failed" if code else "completed"
            self.over(name, call, args, status, job.output)
            self.event("agent_start")
            self.event("turn_start")
            done = {"jobId": name, "type": "bash", "status": status, "label": job.command,
                    "exitCode": code, "durationMs": stamp() - job.started}
            notice = (f"<system-notice>\nBackground job {name} ({job.command}) has {status}.\n"
                      f"{job.output}\n</system-notice>")
            self.message("custom", notice, customType="async-result", display=True,
                         attribution="agent", details={"jobs": [done]})
            self.say(f"job {name} {status}")
            self.finish(None, "completed", None)

    def end_job(self, asked, name):
        with self.changed:
            kept = self.jobs.pop(name, None)
            if not kept:
                said = f'No running background job with id "{name}".'
                self.event("command_output", text=said)
                return self.response(asked, {"agentInvoked": False})
            call, args, job = kept
            job.kill()
            self.event("command_output", text=f"Cancelled background job {name}.")
            self.response(asked, {"agentInvoked": False})
        job.done.wait()
        with self.changed:
            self.over(name, call, args, "cancelled", "[cancelled]\n")
            if not self.running and not self.jobs:
                self.event("agent_end", messages=[], isTerminal=True, yielded=True)
                self.event("session_settled")

    def patch(self, path, text="patched\n"):
        args = {"path": path, "content": text}

        def work(call):
            self.started(call, "write", args)
            title = f"Allow tool: write\nPath: {path}\nContent:\n{text}"
            # "write" asks only for commands.
            allowed = self.allowed("write", call, title)
            if not allowed:
                return self.refused("write", allowed)
            with open(path, "w", encoding="utf-8") as file:
                file.write(text)
            return f"Successfully wrote to {path}", {}, False

        self.tool("write", args, work)

    def form(self):
        return FORM

    def ask(self):
        """A question. Refusing it ends the run."""
        args = {"html": self.form()}
        given, refused = {}, []

        def work(call):
            answer = self.dialog("form", **args)
            self.started(call, "ask", args)
            line = answer.get()
            if self.aborted:
                return "Ask input was cancelled", {}, True
            if line.get("cancelled"):
                refused.append(call)
                return "Ask tool was cancelled by the user", {}, True
            given.update(line.get("data") or {})
            answers = [{"name": name, "question": name, "answer": str(value)}
                       for name, value in given.items()]
            return "User answers:\n" + json.dumps(given, indent=2), {"answers": answers}, False

        self.tool("ask", args, work)
        if refused:
            raise Aborted
        return given

    def retry(self, waiting):
        """The first call fails and its retry is answered. What waited is answered by the caller."""
        message = "500 scripted 500 (type=mock_error)"
        self.assistant([], "error", errorMessage=message)
        self.turn_end("error")
        self.event("auto_retry_start", attempt=1, maxAttempts=2, delayMs=10,
                   errorMessage=message, errorId=135168)
        self.event("agent_end", messages=[], isTerminal=False, yielded=False)
        self.event("agent_start")
        self.event("turn_start")
        self.event("queue_update", steering=[], followUp=[waiting], liveSteered=0)
        self.say("answered")
        self.event("auto_retry_end", success=True, attempt=1)
        self.event("turn_start")
        self.event("queue_update", steering=[], followUp=[], liveSteered=0)
        self.message("user", block(waiting), attribution="user")

    def fail(self, code):
        message = f"{code} scripted {code} (type=mock_error)"
        self.assistant([], "error", errorMessage=message)
        self.turn_end("error")
        if code == "500":
            self.event("agent_end", messages=[], isTerminal=False, yielded=False)
            self.event("auto_retry_start", attempt=1, maxAttempts=1, delayMs=10,
                       errorMessage=message, errorId=135168)
            self.event("turn_start")
            self.assistant([], "error", errorMessage=message)
            self.turn_end("error")
            self.event("auto_retry_end", success=False, attempt=1, finalError=message)
        return {"message": message, "provider": "mock", "model": "mock-a",
                "retryable": code == "500", "httpStatus": int(code)}


def daemon(command):
    """The processes of omp around a service: `omp daemon`, whose parent is not the tool, and
    below it one `omp` with the command. What the kernel calls them is what Devbox looks at."""
    def called(name):
        with open("/proc/self/comm", "w", encoding="utf-8") as file:
            file.write(name)

    if os.fork():
        return
    called("omp daemon")
    if os.fork():
        os.wait()
        return
    called("omp")
    subprocess.run(["bash", "-c", command], timeout=LIMIT, check=False)


if __name__ == "__main__":
    daemon(sys.argv[1])
