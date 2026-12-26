"""A tool nobody has recorded, for the tools a user registers: the protocol as it is written, with nothing of its own.

It answers only what every tool of the protocol has (initialize, session/new, session/prompt, session/cancel) and what
its fake.json announces. Any other method is an error, so a test sees what was sent without having been announced:

    abilities   the agentCapabilities: {"loadSession": true}, {"sessionCapabilities": {"resume": {}}}. None by default
    protocol    the protocolVersion of the answer, 1 by default
    settings    the configOptions of a conversation. Without them there are none
    commands    the commands it lists by name. Without them no list is sent
    options     the choices of an approval, in place of OPTIONS

What an instruction makes it do: run: COMMAND, slow: SECONDS, ask, and anything else is said again.
"""

import json
import signal

from fake_talk import Command, Run, Stopped, Talk, new_id, words

METHOD_NOT_FOUND, BUSY = -32601, -32600
EVERY = ("initialize", "session/new", "session/prompt", "session/cancel")
OPTIONS = [
    {"optionId": "allow", "kind": "allow_once", "name": "Allow"},
    {"optionId": "deny", "kind": "reject_once", "name": "Deny"},
]
FORM = {
    "type": "object",
    "required": ["pm"],
    "properties": {"pm": {"type": "string", "title": "Which one?", "enum": ["bun", "npm"]}},
}


class PlainTalk(Talk):
    asked = 0

    def prompt(self, request, text):
        if self.run:
            self.fake.error(request, BUSY, "a prompt is under way")
        else:
            self.begin(Run(text, request))

    def cancel(self):
        self.halt("cancel")

    def shut(self, sign):
        if sign == signal.SIGTERM:
            self.halt("term")

    def answer(self, run):
        self.keep(run.text)
        try:
            self.act(run.text)
            reason = "end_turn"
        except Stopped:
            reason = "cancelled"
        self.fake.result(run.prompt, {"stopReason": reason})

    def message(self):
        pass

    def chunk(self, text):
        if text:
            self.update("agent_message_chunk", content={"type": "text", "text": text})

    def counted(self):
        pass

    go_on = Talk.say

    def taken_back(self, _):
        """A client that cancels answers what is open by itself."""

    def of_client(self, method, **params):
        PlainTalk.asked += 1
        return self.request(PlainTalk.asked, method, **params)

    def on_ask(self):
        params = {"mode": "form", "message": "Questions", "requestedSchema": FORM}
        answer = self.of_client("elicitation/create", **params) or {}
        accepted = answer.get("action") == "accept"
        self.say("answered: " + json.dumps(answer["content"]) if accepted else "not answered")

    def permit(self, call):
        options = self.fake.script.get("options", OPTIONS)
        answer = self.of_client("session/request_permission", toolCall=call, options=options)
        outcome = (answer or {}).get("outcome", {})
        kinds = {option["optionId"]: option["kind"] for option in options}
        return outcome.get("outcome") == "selected" and not kinds[outcome["optionId"]].startswith("reject")

    def on_run(self, command):
        call = {"toolCallId": new_id("call"), "title": command, "kind": "execute", "rawInput": {"command": command}}
        self.update("tool_call", **call, status="pending")
        if not self.permit(call):
            self.update("tool_call_update", toolCallId=call["toolCallId"], status="failed")
            self.say("not allowed")
            return
        started = Command(self.fake, command, self.folder)
        try:
            self.until(lambda: started.code is not None)
        except Stopped:
            started.kill()
            self.update("tool_call_update", toolCallId=call["toolCallId"], status="failed")
            raise
        self.update(
            "tool_call_update", toolCallId=call["toolCallId"], status="completed", content=words(started.printed())
        )
        self.say("ran")


class PlainAnswers:
    """What `Fake` of fake-acp.py is as this tool."""

    Talk = PlainTalk
    START = {}

    def fresh(self):
        return new_id("plain")

    def ability(self, *names):
        found = self.script.get("abilities", {})
        for name in names:
            found = found.get(name) if isinstance(found, dict) else None
        return found not in (None, False)

    def known(self):
        reopens = {
            "session/load": self.ability("loadSession"),
            "session/resume": self.ability("sessionCapabilities", "resume"),
            "session/set_config_option": "settings" in self.script,
        }
        return (*EVERY, *(method for method, has in reopens.items() if has))

    def receive(self, request, method, params):
        if method in self.known():
            super().receive(request, method, params)
        elif request is not None:
            self.error(request, METHOD_NOT_FOUND, f"Method not found: {method}")

    def introduction(self):
        return {
            "protocolVersion": self.script.get("protocol", 1),
            "agentCapabilities": self.script.get("abilities", {}),
            "agentInfo": {"name": "goose", "title": "Goose ACP", "version": self.script.get("version", "1.2.0")},
        }

    def options(self):
        settings = self.script.get("settings")
        return {"configOptions": settings} if settings else {}

    def greet(self, request, conversation, reply):
        self.result(request, {**reply, **self.options()})
        if "commands" in self.script:
            commands = [{"name": name, "description": f"about {name}"} for name in self.script["commands"]]
            self.update(conversation, "available_commands_update", {"availableCommands": commands})

    def told_options(self, request, _):
        self.result(request, self.options())

    def set(self, _, option, value):
        for setting in self.script["settings"]:
            if setting["id"] == option:
                setting["currentValue"] = value
        return {}

    def talk(self, params):
        return self.talks[params["sessionId"]]

    def on_session_resume(self, request, params):
        self.open(params["sessionId"])
        self.greet(request, params["sessionId"], {})

    def on_session_load(self, request, params):
        """The whole conversation is said again before the reply, which names nothing."""
        id = params["sessionId"]
        self.open(id)
        for text in self.folder.conversations()[id]["texts"]:
            self.update(id, "user_message_chunk", {"content": {"type": "text", "text": text}})
            self.update(id, "agent_message_chunk", {"content": {"type": "text", "text": f"echo: {text}"}})
        self.result(request, self.options() or None)
