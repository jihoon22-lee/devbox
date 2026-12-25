import { messageFor } from "./messages";

test("Windows readiness failures identify supported ports without echoing raw diagnostics", () => {
  const message = messageFor("runtime.def_invalid", { reason: "invalid Windows ports_hint" });
  expect(message.title).toContain("Windows");
  expect(message.action).toContain("portsHint");
  expect(message.action).toContain("64개");
  expect(message.action).toContain("65535");
  expect(messageFor("runtime.def_invalid", { reason: "config.local.toml windows.root is required" }).action).toContain(
    "config.local.toml",
  );
  const unknown = messageFor("runtime.def_invalid", { reason: "private-value" });
  expect(unknown).toEqual(messageFor("runtime.def_invalid"));
});

test("review names the reserved folder variable and how to fix it", () => {
  const message = messageFor("runtime.def_invalid", { reason: "DEVBOX_RUN_FOLDER is reserved" });
  expect(message.action).toContain("DEVBOX_RUN_FOLDER");
});
