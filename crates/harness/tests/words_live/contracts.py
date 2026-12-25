"""Negative cases for the shared fakes. With an argument this is the willing MCP server."""
import contextlib
import io
import json
from pathlib import Path
import queue
import runpy
import sys
import tempfile
import unittest

FIXTURES = Path(__file__).resolve().parents[2] / "fixtures"
sys.path.insert(0, str(FIXTURES))
import asker  # noqa: E402


def server(fault):
    for line in sys.stdin:
        request = json.loads(line)
        method = request["method"]
        with open(sys.argv[2], "a", encoding="utf-8") as log:
            print(method, file=log)
        reply = {"jsonrpc": "2.0", "id": request.get("id")}
        if method == "initialize":
            if fault == "error":
                reply["error"] = {"code": -32602, "message": "no"}
            else:
                reply["result"] = {"protocolVersion": request["params"]["protocolVersion"],
                                   "serverInfo": {"name": "test", "version": "1"},
                                   "capabilities": {} if fault == "no tools" else {"tools": {}}}
        elif method == "tools/list":
            tool = {"name": "ping", "inputSchema": {"type": "object"}}
            if fault == "schema":
                del tool["inputSchema"]
            reply["result"] = {"tools": [None if fault == "bad list" else tool]}
        elif method == "tools/call":
            if fault == "broken":
                print("{", flush=True)
                continue
            part = {"text": "pong"}
            if fault != "untyped":
                part["type"] = "text"
            reply["result"] = {"content": [part], "isError": fault == "refused"}
            if fault == "bad result":
                reply["result"] = None
        else:
            continue
        print(json.dumps(reply), flush=True)


class Contracts(unittest.TestCase):
    def test_mcp(self):
        for fault, expected in [("error", "없음"), ("no tools", "없음"), ("schema", "없음"),
                                ("bad list", "없음"), ("untyped", "Invalid tool result"),
                                ("bad result", "Invalid tool result"), ("broken", "Invalid MCP reply"),
                                ("refused", "pong")]:
            with self.subTest(fault=fault), tempfile.TemporaryDirectory() as folder:
                log = Path(folder) / "methods"
                given = asker.Injected("pipe")
                given.take({"devbox_delegate_test": {"command": sys.executable,
                                                     "args": ["-B", "-I", __file__, fault, str(log)]}})
                process = given.server.process
                try:
                    work = asker.Work(given, "call", "ping {}")
                    self.assertTrue(work.done.wait(10), "worker still waiting")
                    self.assertEqual(work.text, "결과: " + expected)
                finally:
                    given.close()
                    process.wait(3)
                if fault in ("error", "no tools"):
                    self.assertEqual(log.read_text().splitlines(), ["initialize"])

    def test_only_a_live_pi_registration_counts(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "extension.js"
            entry = {"command": "python3", "args": ["server.py"], "exposure": "direct"}
            call = 'pi.registerMcpServer("devbox_delegate_test", ' + json.dumps(entry) + ');'
            path.write_text("export default function (pi) { " + call + " }")
            self.assertEqual(asker.from_extension(path), {"devbox_delegate_test": entry})
            for body in ["// " + call + "\n", call.replace("pi.", "other."),
                         call.replace("direct", "other"), "return; " + call]:
                with self.subTest(body=body):
                    path.write_text("export default function (pi) { " + body + " }")
                    self.assertEqual(asker.from_extension(path), {})

    def test_host_refusal_is_on_the_line(self):
        host = asker.Host(lambda _: None)
        host.tools = ["devbox_ping"]
        into = queue.Queue()
        for refused in (True, False):
            number = host.begin("ping", {}, into)
            result = {"content": [{"type": "text", "text": "pong"}]}
            line = {"id": number, "result": result}
            if refused:
                line["isError"] = True
            host.result(line)
            _, message = into.get(timeout=1)
            self.assertIs(message["result"]["isError"], refused)
            self.assertEqual(asker.text_of(message), "pong")
        for bad in [{"content": [{"text": "pong"}]}, {**result, "isError": True}]:
            with self.subTest(result=bad):
                number = host.begin("ping", {}, into)
                host.result({"id": number, "result": bad})
                self.assertEqual(asker.text_of(into.get(timeout=1)[1]), "Invalid tool result")

    def test_omp_cancellation_releases_each_worker_and_drops_late_answers(self):
        sent = queue.Queue()
        host = asker.Host(sent.put)
        host.tools = ["devbox_ping"]
        for _ in range(3):
            work = asker.Work(host, "call", "ping {}")
            call = sent.get(timeout=2)
            work.cancel()
            self.assertEqual(sent.get(timeout=2)["targetId"], call["id"])
            self.assertTrue(work.done.wait(2), "cancelled worker still waiting")
            host.result({"id": call["id"], "result": {"content": [{"type": "text", "text": "late"}]}})
            self.assertNotIn("late", work.text)

    def test_claude_does_not_print_the_config(self):
        read = runpy.run_path(str(FIXTURES / "claude/fake-claude.py"))["servers_of"]
        errors = io.StringIO()
        with contextlib.redirect_stderr(errors):
            read(['--mcp-config={"key":"secret"', '--mcp-config=/missing/secret'])
        self.assertNotIn("secret", errors.getvalue())
        self.assertIn("--mcp-config", errors.getvalue())


if __name__ == "__main__":
    if len(sys.argv) > 1:
        server(sys.argv[1])
    else:
        unittest.main()
