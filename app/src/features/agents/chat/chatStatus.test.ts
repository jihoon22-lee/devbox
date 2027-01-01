import type { ChatConversation, ChatPending, PauseReason, PendingState } from "../../../rpc/gen/rpc";
import { conversation } from "../test-fixtures";
import { type ChatStatus, chatStatus, resumable, type StatusInput } from "./chatStatus";
import { row, turn } from "./test-composer";

const NOW = 1_000_000;
const ago = (seconds: number) => NOW - seconds * 1000;
const pending = (state: PendingState, seconds = 1): ChatPending => ({
  key: "model",
  value: "m",
  state,
  message: null,
  atMs: ago(seconds),
});
const steering = { steer: true, compact: false, slashText: false, work: false, images: false };
const reserved = row("q", { state: "queued" });
const unsure = row("u", { state: "unknown" });
const paused = (reason: PauseReason, items = [reserved]): Partial<ChatConversation> => ({
  queue: { paused: reason, direct: null, items },
});
const at = (chat?: Partial<ChatConversation>, over: Partial<StatusInput> = {}): StatusInput => ({
  closed: false,
  failed: false,
  read: "ready",
  chat: chat && conversation("c", chat),
  waited: (sinceMs) => NOW - sinceMs,
  text: false,
  command: false,
  ...over,
});

const none: ChatStatus["compose"] = { state: "none", how: "send" };
const locked: ChatStatus["compose"] = { state: "locked", how: "send" };
const queue: ChatStatus["compose"] = { state: "open", how: "queue" };
const send: ChatStatus["compose"] = { state: "open", how: "send" };
const direct: Partial<ChatConversation> = { queue: { paused: null, direct: "i", items: [row("i")] } };
const generation = 0;

test.each<[string, StatusInput, ChatStatus]>([
  ["closed", at({ turn }, { closed: true }), { row: 1, actions: [], compose: none, primary: null }],
  ["first read", at(undefined, { read: "loading" }), { row: 2, actions: [], compose: locked, primary: "compose" }],
  [
    "nothing could be read",
    at(undefined, { read: "error" }),
    { row: 3, actions: ["retry"], compose: locked, primary: "status" },
  ],
  [
    "failed before a tool was started",
    at({ generation }, { failed: true }),
    { row: 4, actions: ["newTask"], compose: locked, primary: "status" },
  ],
  [
    "a declined workspace launch cannot be reopened using its old setup",
    at({ generation: 1, process: "off", needsNewTask: true }, { failed: true }),
    { row: 4, actions: ["newTask"], compose: locked, primary: "status" },
  ],
  [
    "the conversation can require a fresh approval before the task list catches up",
    at({ process: "unknown", needsNewTask: true }),
    { row: 4, actions: ["newTask"], compose: locked, primary: "status" },
  ],
  [
    "a normal failed opening can still be reopened",
    at({ process: "unknown", needsNewTask: false }, { failed: true }),
    { row: 5, actions: ["reopen"], compose: locked, primary: "status" },
  ],
  [
    "failed",
    at({ failure: { type: "lost" } }, { failed: true }),
    { row: 5, actions: ["reopen"], compose: locked, primary: "status" },
  ],
  [
    "failed, and the list told first",
    at({}, { failed: true }),
    { row: 5, actions: ["reopen"], compose: locked, primary: "status" },
  ],
  [
    "failed in a way that may come again",
    at({ failure: { type: "open", why: { type: "tooOld", version: "1" } } }, { failed: true }),
    { row: 5, actions: ["reopen", "inTerminal"], compose: locked, primary: "status" },
  ],
  [
    "failed, and the tool has no record",
    at({ failure: { type: "open", why: { type: "gone" } } }, { failed: true }),
    { row: 5, actions: ["inTerminal", "reopen"], compose: locked, primary: "status" },
  ],
  [
    "failed, and the tool opens nothing again",
    at({ failure: { type: "open", why: { type: "notReopened" } } }, { failed: true }),
    { row: 5, actions: ["inTerminal"], compose: locked, primary: "status" },
  ],
  ["unknown", at({ process: "unknown" }), { row: 6, actions: ["reopen"], compose: locked, primary: "status" }],
  ["starting", at({ process: "starting" }), { row: 7, actions: [], compose: queue, primary: "compose" }],
  [
    "a stop without an answer",
    at({ turn, stopping: ago(11), interrupting: true }),
    { row: 8, actions: ["reopen"], compose: queue, primary: "status" },
  ],
  [
    "a stop by an answer, which did not end the turn",
    at({ turn, stopping: ago(11) }),
    { row: 8, actions: ["reopen", "stop"], compose: queue, primary: "status" },
  ],
  [
    "stopping",
    at({ turn, stopping: ago(9), interrupting: true }),
    { row: 9, actions: [], compose: queue, primary: "compose" },
  ],
  [
    "stopping by an answer",
    at({ turn, stopping: ago(9) }),
    { row: 9, actions: ["stop"], compose: queue, primary: "compose" },
  ],
  [
    "a turn that compacts",
    at({ turn, compacting: ago(31), requests: [3], features: steering }, { text: true }),
    { row: 10, actions: ["stop"], compose: queue, primary: "compose" },
  ],
  [
    "a turn with an open request",
    at({ turn, requests: [3], features: steering }, { text: true }),
    { row: 11, actions: ["stop"], compose: { ...queue, steer: "t1", instead: "t1" }, primary: "request" },
  ],
  [
    "a turn, and nothing written yet",
    at({ turn, features: steering }),
    { row: 12, actions: ["stop"], compose: { ...queue, steer: "t1", instead: "t1" }, primary: "compose" },
  ],
  [
    "a turn, and a text to add",
    at({ turn, features: steering }, { text: true }),
    { row: 12, actions: ["stop"], compose: { ...queue, steer: "t1", instead: "t1" }, primary: "compose" },
  ],
  [
    "a turn, and a command",
    at({ turn, features: steering }, { text: true, command: true }),
    { row: 12, actions: ["stop"], compose: { ...queue, instead: "t1" }, primary: "compose" },
  ],
  [
    "a turn of a tool that takes nothing meanwhile",
    at({ turn }, { text: true }),
    { row: 12, actions: ["stop"], compose: { ...queue, instead: "t1" }, primary: "compose" },
  ],
  ["compacting", at({ compacting: ago(29) }), { row: 13, actions: [], compose: queue, primary: "compose" }],
  [
    "compacting without a sign",
    at({ compacting: ago(31) }),
    { row: 13, actions: ["reopen"], compose: queue, primary: "status" },
  ],
  ["sending", at({ sending: ago(29) }), { row: 14, actions: [], compose: queue, primary: "compose" }],
  [
    "sending without a sign",
    at({ sending: ago(31) }),
    { row: 14, actions: ["reopen"], compose: queue, primary: "status" },
  ],
  ["a request without a turn", at({ requests: [3] }), { row: 15, actions: [], compose: queue, primary: "request" }],
  [
    "a refused setting",
    at({ pending: [pending("confirm"), pending("refused")] }),
    { row: 16, actions: ["cancelSetting"], compose: queue, primary: "status" },
  ],
  [
    "a setting to confirm",
    at({ pending: [pending("confirm")] }),
    { row: 17, actions: ["confirmSetting", "cancelSetting"], compose: queue, primary: "status" },
  ],
  [
    "a setting that waits for the folder",
    at({ pending: [pending("waiting")], ...paused("trust") }, { text: true }),
    { row: 18, actions: [], compose: queue, primary: "queue" },
  ],
  [
    "a setting without an answer",
    at({ pending: [pending("asked", 31)] }),
    { row: 19, actions: ["reopen"], compose: queue, primary: "status" },
  ],
  [
    "a setting on its way",
    at({ pending: [pending("asked", 29)] }),
    { row: 20, actions: [], compose: send, primary: "compose" },
  ],
  [
    "a setting that waits",
    at({ pending: [pending("waiting", 31)] }),
    { row: 20, actions: [], compose: send, primary: "compose" },
  ],
  [
    "a setting on its way, and an instruction before it",
    at({ pending: [pending("asked")], ...direct }),
    { row: 20, actions: [], compose: queue, primary: "compose" },
  ],
  ["off", at({ process: "off" }), { row: 21, actions: [], compose: send, primary: "compose" }],
  [
    "off, and an instruction that goes first",
    at({ process: "off", ...direct }),
    { row: 21, actions: [], compose: queue, primary: "compose" },
  ],
  ["at rest", at({}), { row: 22, actions: [], compose: send, primary: "compose" }],
  [
    "at rest, and an instruction that goes first",
    at(direct),
    { row: 22, actions: [], compose: queue, primary: "compose" },
  ],
  [
    "a queue that was stopped, and nothing written",
    at(paused("interrupted")),
    { row: 22, actions: [], compose: send, primary: "queue" },
  ],
  [
    "a queue that was stopped, and a text",
    at(paused("interrupted"), { text: true }),
    { row: 22, actions: [], compose: send, primary: "compose" },
  ],
  [
    "an instruction whose delivery is unknown, whatever is written",
    at(paused("unknown", [reserved, unsure]), { text: true }),
    { row: 22, actions: [], compose: send, primary: "check" },
  ],
  [
    "the same, and the tool is off",
    at({ process: "off", ...paused("unknown", [unsure]) }),
    { row: 21, actions: [], compose: send, primary: "check" },
  ],
  [
    "the same during an answer: its record cannot be looked at",
    at({ turn, ...paused("unknown", [unsure]) }),
    { row: 12, actions: ["stop"], compose: { ...queue, instead: "t1" }, primary: "compose" },
  ],
])("%s", (_name, input, expected) => {
  expect(chatStatus(input)).toEqual(expected);
});

const REASONS: PauseReason[] = [
  "user",
  "interrupted",
  "failed",
  "restarted",
  "ended",
  "replaced",
  "returned",
  "unknown",
  "trust",
  "setting",
];

test("a queue goes on only when nothing else has to be settled first", () => {
  const goesOn = REASONS.filter((reason) => resumable(conversation("c", paused(reason)), false));
  expect(goesOn).toEqual(REASONS.filter((reason) => reason !== "unknown" && reason !== "setting"));
  expect(REASONS.some((reason) => resumable(conversation("c", paused(reason)), true))).toBe(false);
  expect(resumable(conversation("c"), false)).toBe(false);
  // Nor when nothing waits for it, except that a changed setting waits for the answer about the folder.
  const alone = REASONS.filter((reason) => resumable(conversation("c", paused(reason, [])), false));
  expect(alone).toEqual(["trust"]);
  const first = { queue: { paused: "user" as const, direct: "q", items: [reserved] } };
  expect(resumable(conversation("c", first), false)).toBe(false);
  expect(resumable(conversation("c", { ...paused("trust"), needsNewTask: true }), false)).toBe(false);
});

test.each(["on", "off"] as const)("a blocked opening has Continue with an empty queue while %s", (process) => {
  const queue = { paused: "seats" as const, items: [], direct: null, reopening: true };
  const input = at({ process, queue, pending: [pending("waiting")] });
  expect(chatStatus(input).primary).toBe("queue");
});

const BOTH = [false, true];
const settings: { list: ChatPending[]; blocks: boolean; waits?: boolean }[] = [
  { list: [], blocks: false },
  { list: [pending("waiting")], blocks: false, waits: true },
  { list: [pending("asked", 29)], blocks: false },
  { list: [pending("asked", 31)], blocks: true },
  { list: [pending("refused")], blocks: true },
  { list: [pending("confirm")], blocks: true },
];

/** Every pair of what the table looks at. `visit` gets the same objects again and again, changed. */
function everyState(visit: (input: StatusInput, chat: ChatConversation, setting: (typeof settings)[number]) => void) {
  const chat = conversation("c", {
    queue: { paused: null, direct: null, items: [reserved] },
    features: { ...steering },
  });
  const input = at(undefined, { chat });
  for (const process of ["off", "starting", "on", "unknown"] as const)
    for (const open of [null, turn])
      for (const stopping of [null, ago(9), ago(11)])
        for (const compacting of [null, ago(29), ago(31)])
          for (const sending of [null, ago(29), ago(31)])
            for (const requests of [[], [3]])
              for (const setting of settings) {
                Object.assign(chat, { process, turn: open, stopping, compacting, sending, requests });
                chat.pending = setting.list;
                for (const reason of [null, ...REASONS])
                  for (const first of [null, "i"])
                    for (const failed of BOTH)
                      for (const text of BOTH)
                        for (const command of BOTH)
                          for (const steer of BOTH) {
                            chat.queue.paused = reason;
                            chat.queue.direct = first;
                            chat.features.steer = steer;
                            Object.assign(input, { failed, text, command });
                            visit(input, chat, setting);
                          }
              }
}

test("every state has one way forward, and offers nothing that the daemon would refuse", () => {
  const wrong = new Map<string, string>();
  let count = 0;
  everyState((input, chat, setting) => {
    count++;
    const status = chatStatus(input);
    const { compose, primary, actions, row } = status;
    const must = (name: string, holds: boolean) => {
      if (!holds && !wrong.has(name)) wrong.set(name, JSON.stringify({ input, status }));
    };
    const { turn, queue } = chat;
    const busy = !!turn || chat.requests.length > 0 || chat.sending !== null || chat.compacting !== null;
    const running = chat.process === "on" || chat.process === "off";
    const held = setting.blocks || (!!setting.waits && queue.paused === "trust");
    must("one primary", primary !== null);
    must("locked", (compose.state === "locked") === (row >= 2 && row <= 6) && compose.state !== "none");
    must(
      "send",
      compose.state !== "open" ||
        compose.how !== "send" ||
        (!busy && queue.direct === null && running && !input.failed && !held),
    );
    const open = !!turn && chat.stopping === null && chat.compacting === null && !input.failed && running;
    must("steer", compose.steer === (open && chat.features.steer && !input.command ? "t1" : undefined));
    must("instead", compose.instead === (open ? "t1" : undefined));
    must("queue", primary !== "queue" || resumable(chat, input.failed));
    must("check", primary !== "check");
    must("status", primary !== "status" || (actions.length > 0 && actions[0] !== "stop"));
    must("request", primary !== "request" || chat.requests.length > 0);
    must("stop", !actions.includes("stop") || !!turn);
    must("compose", primary !== "compose" || compose.state !== "none");
  });
  expect(Object.fromEntries(wrong)).toEqual({});
  expect(count).toBe(4 * 2 * 3 * 3 * 3 * 2 * 6 * 11 * 2 * 2 * 2 * 2 * 2);
});

test("a closed task offers nothing, whatever its tool was doing", () => {
  let offered = 0;
  everyState((input) => {
    const { primary, actions, compose } = chatStatus({ ...input, closed: true });
    if (primary !== null || actions.length || compose.state !== "none") offered++;
  });
  expect(offered).toBe(0);
});
