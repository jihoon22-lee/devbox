import { waitFor } from "@testing-library/react";
import type { AttachPiece } from "../../../../rpc/gen/rpc";
import { ProjectWire } from "../../../projects/test-wire";
import { chatTask, conversation } from "../../test-fixtures";
import { partsOf, useParts } from "./parts";
import { addFiles, dropUploads, insertText, removeUnknown, retryUpload, stopUpload, uploadsOf } from "./upload";

const task = chatTask("c");
const features = { ...conversation("c").features, images: true };
const png = new File([new Uint8Array([137, 80, 78, 71, 13, 10, 26, 10])], "C:\\private\\test.png");
let wire: ProjectWire;
beforeEach(async () => {
  localStorage.clear();
  useParts.setState({ parts: {} });
  wire = new ProjectWire();
  wire.client.start();
  await waitFor(() => expect(wire.client.state).toBe("ready"));
});
afterEach(() => {
  dropUploads(["c"]);
  wire.client.stop();
});
const ask = async (count = 1) => {
  await waitFor(() => expect(wire.requests("agents.attach")).toHaveLength(count), { timeout: 10000 });
  return wire.request("agents.attach", -1).params as AttachPiece;
};
function done({ image, name, size }: AttachPiece) {
  wire.reply("agents.attach", { received: size, done: { id: image, name, size, mime: "image/png" } });
}
function refuse(code: string, detail: unknown) {
  wire.deliver({ type: "response", id: wire.request("agents.attach", -1).id, error: { code, detail } });
}
test("a text file name stays private until masked, even behind another pick", async () => {
  const name = "private-name.txt";
  const stored = vi.spyOn(Storage.prototype, "setItem");
  try {
    addFiles(wire.client, task, features, [png, new File(["글"], name)]);
    const first = await ask();
    done(first);
    await waitFor(() => expect(uploadsOf("c")[0]?.text).toBe("글"));
    const inserting = insertText("c", uploadsOf("c")[0]!.image);
    wire.deliver({ type: "response", id: wire.request("secrets.mask").id, error: { code: "secrets_locked" } });
    await inserting;
    expect(uploadsOf("c")[0]?.message).toContain("잠겨");
    expect(stored.mock.calls.some(([, value]) => value.includes(name))).toBe(false);
  } finally {
    stored.mockRestore();
  }
});

test("a reservation that did not reach storage blocks the first piece until retry", async () => {
  const writes = vi.spyOn(Storage.prototype, "setItem").mockImplementationOnce(() => {
    throw new Error("quota");
  });
  try {
    addFiles(wire.client, task, features, [png]);
    await waitFor(() => expect(uploadsOf("c")[0]?.state).not.toBe("reading"));
    expect(wire.requests("agents.attach")).toHaveLength(0);
    expect(uploadsOf("c")[0]).toMatchObject({ state: "failed", retry: true });
    const image = uploadsOf("c")[0]!.image;
    vi.resetModules();
    const other = await import("./upload");
    const clean = other.removeUnknown(wire.client, "c");
    wire.reply("agents.attachments", { images: [] });
    await clean;
    retryUpload("c", image);
    expect((await ask()).image).toBe(image);
    expect(JSON.parse(localStorage.getItem("devbox.agentParts")!).c.pending[0].id).toBe(image);
    const again = other.removeUnknown(wire.client, "c");
    wire.reply("agents.attachments", { images: [image] });
    await again;
    expect(wire.requests("agents.attachment_remove")).toHaveLength(0);
  } finally {
    writes.mockRestore();
  }
});

test("inline SVG in source is text but an SVG document is not", async () => {
  const source = 'const icon = "<svg></svg>"';
  addFiles(wire.client, task, features, [
    new File([source], "icon.ts"),
    new File(['<?xml version="1.0"?><!-- hi --><svg/>'], "art"),
    new File(["<!DOCTYPE svg [<!ELEMENT svg EMPTY>]><svg/>"], "art.svg"),
  ]);
  await waitFor(() => expect(uploadsOf("c").every((p) => p.state === "failed")).toBe(true));
  expect(uploadsOf("c")[0]?.text).toBe(source);
  expect(uploadsOf("c")[1]?.text).toBeUndefined();
  expect(uploadsOf("c")[2]?.text).toBeUndefined();
});

test("an_upload_goes_on_where_the_daemon_is", async () => {
  addFiles(wire.client, task, features, [new File([png, new Uint8Array(524288)], "one"), png]);
  const first = await ask();
  expect(atob(first.data)).toHaveLength(524288);
  expect(first.sha256).toMatch(/^[a-f0-9]{64}$/);
  expect(partsOf("c").pending[0]?.id).toBe(first.image);
  refuse("agents.image_offset", { received: 524287 });
  const next = await ask(2);
  expect(next).toMatchObject({ image: first.image, offset: 524287, sha256: first.sha256 });
  expect(atob(next.data)).toHaveLength(9);
  done(next);
  const last = await ask(3);
  expect(last.name).toBe("test.png");
  done(last);
  await waitFor(() => expect(partsOf("c").images.map((x) => x.id)).toEqual([first.image, last.image]));
  expect(partsOf("c").pending).toEqual([]);
  expect(localStorage.getItem("devbox.agentParts")).not.toContain("data:");
});
test("a_lost_connection_keeps_the_same_image", async () => {
  addFiles(wire.client, task, features, [png]);
  const first = await ask();
  const requestId = wire.request("agents.attach").clientRequestId;
  wire.close();
  await Promise.resolve();
  expect(uploadsOf("c")[0]?.state).toBe("sending");
  wire.connect();
  expect(await ask(2)).toEqual(first);
  expect(requestId).toEqual(expect.any(String));
  expect(wire.request("agents.attach", 1).clientRequestId).toBe(requestId);
});
test("a second window removes an unfinished picture before its last answer", async () => {
  addFiles(wire.client, task, features, [png]);
  const first = await ask();
  localStorage.removeItem("devbox.agentParts");
  done(first);
  await waitFor(() => expect(uploadsOf("c")).toEqual([]));
  expect(partsOf("c").images).toEqual([]);
  expect(wire.requests("agents.attachment_remove")).toHaveLength(1);
});
test("a deleted task cannot be brought back by an answer", async () => {
  const deleted = chatTask("gone");
  addFiles(wire.client, deleted, features, [png]);
  const first = await ask();
  dropUploads([deleted.id]);
  useParts.getState().forget([deleted.id]);
  done(first);
  await Promise.resolve();
  expect(uploadsOf(deleted.id)).toEqual([]);
  expect(partsOf(deleted.id).images).toEqual([]);
});
test("a failed preparation is explained on the picture", async () => {
  addFiles(wire.client, chatTask("c", "failed"), features, [png]);
  await ask();
  refuse("agents.bad_state", {});
  await waitFor(() =>
    expect(uploadsOf("c")[0]).toMatchObject({
      state: "failed",
      message: "작업이 준비되지 않아 그림을 넣을 수 없습니다",
    }),
  );
});
test("neither an archive nor markup is offered as a text file", async () => {
  addFiles(wire.client, task, features, [
    new File(["<svg />"], "one"),
    new File(["%PDF-1"], "two"),
    new File([new Uint8Array([80, 75, 3, 4])], "three"),
    new File([new Uint8Array([255])], "four"),
    new File(["a".repeat(65537)], "five"),
  ]);
  await waitFor(() => expect(uploadsOf("c").every((row) => row.state === "failed")).toBe(true));
  expect(partsOf("c").pending).toEqual([]);
  expect(uploadsOf("c")).toHaveLength(5);
  for (const row of uploadsOf("c")) expect(row.message).toContain("이 파일은 보낼 수 없습니다");
});
test("a_removed_image_goes_after_its_last_piece", async () => {
  addFiles(wire.client, task, features, [png]);
  const first = await ask();
  stopUpload(wire.client, "c", first.image);
  expect(partsOf("c").pending).toEqual([]);
  expect(wire.requests("agents.attachment_remove")).toHaveLength(0);
  done(first);
  await waitFor(() => expect(wire.requests("agents.attachment_remove")).toHaveLength(1));
  expect(partsOf("c").images).toEqual([]);
});
test("images_of_a_lost_draft_make_room", async () => {
  const clean = removeUnknown(wire.client, "c");
  const images = Array.from({ length: 8 }, (_, i) => String(i));
  wire.reply("agents.attachments", { images });
  await waitFor(() => expect(wire.requests("agents.attachment_remove")).toHaveLength(8));
  for (const { id } of wire.requests("agents.attachment_remove")) wire.deliver({ type: "response", id, result: {} });
  await clean;
  addFiles(wire.client, task, features, [png]);
  done(await ask());
  await waitFor(() => expect(partsOf("c").images).toHaveLength(1));
  const again = removeUnknown(wire.client, "c");
  localStorage.setItem(
    "devbox.agentParts",
    JSON.stringify({ c: { ...partsOf("c"), pending: [{ id: "other", name: "another" }] } }),
  );
  wire.reply("agents.attachments", { images: ["other", partsOf("c").images[0]!.id] });
  await again;
  expect(wire.requests("agents.attachment_remove")).toHaveLength(8);
});
test("eight pictures still being put in elsewhere count before a new upload", async () => {
  const pending = Array.from({ length: 8 }, (_, i) => ({ id: String(i), name: "다른 그림" }));
  useParts.getState().change("c", (now) => ({ ...now, pending }));
  addFiles(wire.client, task, features, [png]);
  await waitFor(() => expect(uploadsOf("c")[0]?.message).toContain("8개"));
  expect(wire.requests("agents.attach")).toHaveLength(0);
});
test("no_image_goes_to_a_task_that_is_not_ready", async () => {
  addFiles(wire.client, chatTask("c", "preparing"), features, [png]);
  await waitFor(() =>
    expect(uploadsOf("c")[0]?.message).toBe(
      "작업을 준비하는 중이라 아직 그림을 넣을 수 없습니다. 준비가 끝나면 다시 넣으세요.",
    ),
  );
  expect(wire.requests("agents.attach")).toHaveLength(0);
});
test("an invisible limit is cleaned once before a retry is offered", async () => {
  addFiles(wire.client, task, features, [png]);
  const first = await ask();
  refuse("agents.image_refused", { reason: "count" });
  await waitFor(() => expect(wire.requests("agents.attachments")).toHaveLength(1));
  wire.reply("agents.attachments", { images: [] });
  expect(await ask(2)).toEqual(first);
  refuse("agents.image_refused", { reason: "size" });
  await waitFor(() =>
    expect(uploadsOf("c")[0]?.message).toBe("화면에 없는 그림이 이 대화에 남아 있어 넣지 못했습니다"),
  );
});
