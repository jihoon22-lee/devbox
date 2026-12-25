"""The MCP client of the fake tools, and the four words they all know:

    call: <name> <JSON>     one call of a tool that was given: `결과: <text>`, or `결과: 없음` without that tool
    calls: [[name, arguments], ...]   all out at once, a `결과:` line each in the order the results come
    shell: <command>        runs it unasked and answers what it printed
    tools                   the names of the tools that were given

The server is started the way the real tool starts it, which the check of the caller is proven against: who is its
parent and what is its standard input (the "Way in" table of PR11's tool facts).

    "pipe"    the tool itself, over pipes (Codex, Antigravity)
    "socket"  the tool itself, over a socket pair (Claude Code, Pi, the synthetic one)
    "child"   a child of the tool that runs the same program, over a socket pair (OpenCode)

omp starts none: it says each call in a line of its own (`Host`). Only Devbox's server is started, by its name.
"""

import json
import os
import pty
import queue
import re
import socket
import subprocess
import sys
import tempfile
import threading

WORDS = ("call", "calls", "shell", "tools")
OURS = "devbox_delegate_"
# What Codex gives a server of its own environment, beside what the entry names.
CODEX_ENV = ("HOME", "LANG", "PATH", "TERM", "TMPDIR")
NONE = "없음"


def start(shape, argv, env=None, cwd=None):
    """The process, where its lines are written and read, and what ends its input."""
    options = {"stderr": subprocess.DEVNULL, "env": env, "cwd": cwd}
    if shape == "pipe":
        process = subprocess.Popen(argv, stdin=subprocess.PIPE, stdout=subprocess.PIPE, **options)
        return process, process.stdin, process.stdout, process.stdin.close
    ours, theirs = socket.socketpair()
    with theirs:
        process = subprocess.Popen(argv, stdin=theirs, stdout=theirs, **options)
    return process, ours.makefile("wb"), ours.makefile("rb"), lambda: ours.shutdown(socket.SHUT_WR)


class Server:
    """One started server. It is greeted beside the tool, which does not wait for it."""

    def __init__(self, shape, command, arguments, env, cwd):
        argv = [command, *arguments]
        if shape == "child":
            argv = [sys.executable, os.path.realpath(__file__), "serve", *argv]
        self.process, self.input, output, self.end = start(shape, argv, env, cwd)
        self.lock = threading.Lock()
        self.waiting, self.number, self.over, self.listed = {}, 0, False, []
        self.ready = threading.Event()
        threading.Thread(target=self.read, args=(output,), daemon=True).start()
        threading.Thread(target=self.greet, daemon=True).start()

    def greet(self):
        answer = queue.Queue()
        about = {"protocolVersion": "2025-06-18", "capabilities": {},
                 "clientInfo": {"name": "fake-tool", "version": "1"}}
        self.request("initialize", about, answer)
        answer.get()
        self.send({"method": "notifications/initialized"})
        self.request("tools/list", {}, answer)
        self.listed = [tool["name"] for tool in answer.get()[1].get("result", {}).get("tools", [])]
        self.ready.set()

    def read(self, output):
        for line in output:
            message = json.loads(line)
            if "method" not in message:
                with self.lock:
                    waiting = self.waiting.pop(message.get("id"), None)
                if waiting:
                    waiting.put((message["id"], message))
        with self.lock:
            self.over, waiting, self.waiting = True, self.waiting, {}
        for number, one in waiting.items():
            one.put((number, {"error": {"message": "Connection closed"}}))

    def send(self, message):
        with self.lock:
            try:
                self.input.write((json.dumps({"jsonrpc": "2.0", **message}) + "\n").encode())
                self.input.flush()
            except (OSError, ValueError):  # it is gone, which its reader tells
                pass

    def request(self, method, params, into):
        """Puts the answer into `into` once it comes, with the number that is given back here."""
        with self.lock:
            self.number += 1
            number, over = self.number, self.over
            if not over:
                self.waiting[number] = into
        if over:
            into.put((number, {"error": {"message": "Connection closed"}}))
        else:
            self.send({"id": number, "method": method, "params": params})
        return number

    def close(self):
        try:
            self.end()
        except OSError:
            pass


class Injected:
    """The server of one conversation, `None` until one is given."""

    def __init__(self, shape, cancels=True):
        self.shape, self.cancels, self.server = shape, cancels, None

    def take(self, servers, cwd=None, base=None):
        """`servers` is {name: {"command", "args", "env"}}, what the tool was just opened with: without ours it has
        none, also when it had one before. `base` are the only variables it hands on."""
        self.close()
        for name, entry in servers.items():
            if name.startswith(OURS):
                kept = os.environ if base is None else {key: os.environ[key] for key in base if key in os.environ}
                env = {**kept, **(entry.get("env") or {})}
                self.server = Server(self.shape, entry["command"], entry.get("args", []), env, cwd)

    def names(self):
        if self.server is None:
            return []
        self.server.ready.wait()
        return self.server.listed

    def begin(self, name, arguments, into):
        return self.server.request("tools/call", {"name": name, "arguments": arguments}, into)

    def cancel(self, numbers):
        if self.cancels and self.server:
            for number in numbers:
                self.server.send({"method": "notifications/cancelled", "params": {"requestId": number}})

    def close(self):
        if self.server:
            self.server.close()
            self.server = None


class Host:
    """The tools omp is given by `set_host_tools`. `send` writes a line of the tool."""

    PREFIX = "devbox_"

    def __init__(self, send):
        self.send, self.tools, self.waiting, self.number = send, [], {}, 0
        self.lock = threading.Lock()

    def names(self):
        return [name.removeprefix(self.PREFIX) for name in self.tools]

    def begin(self, name, arguments, into):
        with self.lock:
            self.number += 1
            number = f"host-{self.number}"
            self.waiting[number] = into
        tool = name if name in self.tools else self.PREFIX + name
        self.send({"type": "host_tool_call", "id": number, "toolCallId": f"call_{self.number}_0",
                   "toolName": tool, "arguments": arguments})
        return number

    def result(self, line):
        """A `host_tool_result`. One that was called back is dropped."""
        with self.lock:
            into = self.waiting.pop(line.get("id"), None)
        if into:
            into.put((line["id"], {"result": line.get("result", {})}))

    def cancel(self, numbers):
        for number in numbers:
            with self.lock:
                known = self.waiting.pop(number, None)
            if known:
                self.send({"type": "host_tool_cancel", "id": f"cancel-{number}", "targetId": number})


def text_of(message):
    if "error" in message:
        return message["error"].get("message", "")
    return "".join(part.get("text", "") for part in message["result"].get("content", []))


class Work:
    """One of the words, done beside the tool, which goes on reading its lines. `text` is its answer once `done`
    is set. `terminal`: a command reads a terminal and not /dev/null (Antigravity). `apart`: another program stands
    between the tool's child and the command (OpenCode)."""

    def __init__(self, given, verb, rest, cwd=None, terminal=False, apart=False):
        self.given, self.cwd, self.terminal, self.apart = given, cwd, terminal, apart
        self.text, self.done = "", threading.Event()
        self.lock, self.stopped, self.out, self.command = threading.Lock(), False, [], None
        threading.Thread(target=self.run, args=(verb, rest), daemon=True).start()

    def run(self, verb, rest):
        try:
            self.text = getattr(self, f"word_{verb}")(rest)
        except (OSError, ValueError) as error:
            self.text = f"결과: {error}"
        self.done.set()

    def cancel(self):
        """The turn was stopped."""
        with self.lock:
            self.stopped = True
            self.given.cancel(self.out)
            if self.command and self.command.poll() is None:
                try:
                    os.killpg(self.command.pid, 9)
                except ProcessLookupError:
                    pass

    def ask(self, calls):
        """A line for each, in the order their results come; those of no tool that was given come first."""
        names, into, said, out = self.given.names(), queue.Queue(), [], 0
        for name, arguments in calls:
            with self.lock:
                if self.stopped:
                    return ""
                if name in names:
                    self.out.append(self.given.begin(name, arguments, into))
                    out += 1
                else:
                    said.append(f"결과: {NONE}")
        for _ in range(out):
            number, message = into.get()
            with self.lock:
                self.out.remove(number)
            said.append(f"결과: {text_of(message)}")
        return "\n".join(said)

    def word_call(self, rest):
        name, _, arguments = rest.partition(" ")
        return self.ask([(name, json.loads(arguments or "{}"))])

    def word_calls(self, rest):
        return self.ask(json.loads(rest))

    def word_tools(self, _):
        return f"결과: {', '.join(self.given.names()) or NONE}"

    def word_shell(self, command):
        argv = ["bash", "-c", command]
        if self.apart:
            # A program of the tool that runs the same file starts another one, which starts the command.
            argv = [sys.executable, os.path.realpath(__file__), "shell", command]
        ends = pty.openpty() if self.terminal else ()
        try:
            with tempfile.TemporaryFile() as output:
                with self.lock:
                    if self.stopped:
                        return ""
                    self.command = subprocess.Popen(
                        argv, cwd=self.cwd, stdin=ends[1] if ends else subprocess.DEVNULL, stdout=output,
                        stderr=subprocess.STDOUT, start_new_session=True)
                self.command.wait()
                output.seek(0)
                return output.read().decode(errors="replace")
        finally:
            for end in ends:
                os.close(end)


def from_extension(path):
    """The servers that a Pi extension of Devbox's registers: its values are written as JSON."""
    with open(path, encoding="utf-8") as file:
        text = file.read()
    decoder, servers = json.JSONDecoder(), {}
    for part in text.split("registerMcpServer(")[1:]:
        name, at = decoder.raw_decode(part.lstrip())
        entry = servers[name] = {}
        for key in ("command", "args"):
            found = re.search(rf'\b{key}"?\s*:\s*', part)
            if found:
                entry[key] = decoder.raw_decode(part, found.end())[0]
    return servers


def serve(argv):
    """The child of "child": it starts the server over a socket pair and carries the lines both ways."""
    process, to, back, end = start("socket", argv)

    def carry(source, target):
        for line in source:
            target.write(line)
            target.flush()

    returned = threading.Thread(target=carry, args=(back, sys.stdout.buffer), daemon=True)
    returned.start()
    carry(sys.stdin.buffer, to)
    end()
    returned.join(5)
    process.wait(5)


if __name__ == "__main__":
    if sys.argv[1] == "serve":
        serve(sys.argv[2:])
    else:
        # "shell": `sh` stays as the parent of the command, as another program does in OpenCode.
        sys.exit(subprocess.run(["sh", "-c", 'bash -c "$1"; exit $?', "sh", sys.argv[2]]).returncode)
