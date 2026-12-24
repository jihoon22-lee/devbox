import type { Check } from "../../../rpc/gen/rpc";
import { toolCards } from "./toolChecks";

const row = (id: string, tool = false): Check => ({
  id,
  status: "ok",
  message: id,
  fix: null,
  ...(tool ? { tool: { result: "ok", login: { state: "missing" }, interactive: { state: "missing" } } } : {}),
});

it("joins a tool's sign-in and hook rows to its card and keeps the rest apart", () => {
  const { cards, other } = toolCards([
    row("systemd"),
    row("tool.codex", true),
    row("tool.docker", true),
    row("tool.claude", true),
    row("tool.git", true),
    row("hook.claude"),
    row("auth.claude"),
    row("auth.gh"),
    row("tool.gh", true),
    row("hook.binary"),
    row("tool.tmux"),
  ]);
  expect(cards.map((card) => [card.id, card.name, card.group])).toEqual([
    ["tool.git", "Git", "dev"],
    ["tool.gh", "GitHub CLI", "dev"],
    ["tool.docker", "Docker", "dev"],
    ["tool.claude", "Claude Code", "agent"],
    ["tool.codex", "Codex", "agent"],
  ]);
  expect(cards.find((card) => card.id === "tool.claude")?.ids).toEqual(["tool.claude", "auth.claude", "hook.claude"]);
  expect(cards.find((card) => card.id === "tool.gh")?.rows.map((check) => check.id)).toEqual(["tool.gh", "auth.gh"]);
  // A row of an old daemon carries no `tool` and stays with the other checks.
  expect(other.map((check) => check.id)).toEqual(["systemd", "hook.binary", "tool.tmux"]);
});

it("names Antigravity and keeps a tool it does not know with the agents", () => {
  const { cards } = toolCards([row("tool.newagent", true), row("tool.agy", true)]);
  expect(cards.map((card) => [card.name, card.group])).toEqual([
    ["Antigravity", "agent"],
    ["newagent", "agent"],
  ]);
});
