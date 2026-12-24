import { waitFor } from "@testing-library/react";
import { FolderWire, view } from "../../folders/test-wire";
import { folderSearch, searchOf } from "./folderSearch";

const hits = (...paths: string[]) => ({ items: paths.map((path) => ({ path, kind: "file" })), truncated: false });

async function opened() {
  const wire = new FolderWire();
  wire.client.start();
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  return { wire, search: folderSearch(wire.client, "t1") };
}

test("the_folder_opens_on_the_first_search_only", async () => {
  const { wire, search } = await opened();
  expect(wire.requests("folders.open")).toHaveLength(0);
  const first = search.find("");
  expect((await wire.sends("folders.open")).params).toEqual({ task: "t1" });
  await wire.answer("folders.open", view("v1"));
  expect((await wire.sends("folders.find")).params).toEqual({ view: "v1", query: "", limit: 50 });
  await wire.answer("folders.find", hits("a"));
  await expect(first).resolves.toEqual(hits("a"));
  for (const [at, query] of ["b", "c"].entries()) {
    const next = search.find(query);
    await wire.answer("folders.find", hits(query), at + 2);
    await expect(next).resolves.toEqual(hits(query));
  }
  expect(wire.requests("folders.open")).toHaveLength(1);
});

test.each(["folders.not_found", "folders.gone"])("a_dropped_view_is_opened_once_more: %s", async (code) => {
  const { wire, search } = await opened();
  const first = search.find("me");
  await wire.answer("folders.open", view("v1"));
  await wire.sends("folders.find");
  await wire.refuse("folders.find", code);
  await wire.answer("folders.open", view("v2"), 2);
  expect((await wire.sends("folders.find", 2)).params).toEqual({ view: "v2", query: "me", limit: 50 });
  await wire.answer("folders.find", hits("a"), 2);
  await expect(first).resolves.toEqual(hits("a"));
});

test.each(["folders.not_found", "folders.gone"])("a view that is dropped twice is told: %s", async (code) => {
  const { wire, search } = await opened();
  const failed = expect(search.find("x")).rejects.toMatchObject({ code });
  await wire.answer("folders.open", view("v1"));
  await wire.sends("folders.find");
  await wire.refuse("folders.find", code);
  await wire.answer("folders.open", view("v2"), 2);
  await wire.sends("folders.find", 2);
  await wire.refuse("folders.find", code);
  await failed;
  // Not again by itself.
  expect(wire.requests("folders.open")).toHaveLength(2);
  // The next letter tries anew.
  void search.find("xy").catch(() => {});
  await wire.sends("folders.open", 3);
});

test("a view that cannot be opened is asked for twice in all, and again by the next search", async () => {
  const { wire, search } = await opened();
  const failed = expect(search.find("a")).rejects.toMatchObject({ code: "folders.gone" });
  await wire.sends("folders.open");
  await wire.refuse("folders.open", "folders.gone");
  await wire.sends("folders.open", 2);
  await wire.refuse("folders.open", "folders.gone");
  await failed;
  expect(wire.requests("folders.open")).toHaveLength(2);
  void search.find("ab").catch(() => {});
  await wire.sends("folders.open", 3);
});

test("another refusal is told as it is and keeps the view", async () => {
  const { wire, search } = await opened();
  const failed = expect(search.find("a")).rejects.toMatchObject({ code: "folders.no_permission" });
  await wire.answer("folders.open", view("v1"));
  await wire.sends("folders.find");
  await wire.refuse("folders.find", "folders.no_permission");
  await failed;
  void search.find("ab").catch(() => {});
  await wire.sends("folders.find", 2);
  expect(wire.requests("folders.open")).toHaveLength(1);
});

test("an_older_answer_is_dropped", async () => {
  const { wire, search } = await opened();
  const first = search.find("a");
  await wire.answer("folders.open", view("v1"));
  await wire.sends("folders.find");
  const second = search.find("ab");
  await wire.sends("folders.find", 2);
  wire.deliver({ type: "response", id: wire.request("folders.find", 0).id, result: hits("a") });
  await expect(first).resolves.toBeUndefined();
  await wire.answer("folders.find", hits("ab"), 2);
  await expect(second).resolves.toEqual(hits("ab"));
});

test("an older refusal is dropped too, and opens nothing", async () => {
  const { wire, search } = await opened();
  const first = search.find("a");
  await wire.answer("folders.open", view("v1"));
  await wire.sends("folders.find");
  void search.find("ab");
  await wire.sends("folders.find", 2);
  await wire.refuse("folders.find", "folders.not_found", 0);
  await expect(first).resolves.toBeUndefined();
  expect(wire.requests("folders.open")).toHaveLength(1);
});

test("one view for a task of a daemon, however often its box is drawn", () => {
  const [one, other] = [new FolderWire(), new FolderWire()];
  expect(searchOf(one.client, "t1")).toBe(searchOf(one.client, "t1"));
  expect(searchOf(one.client, "t2")).not.toBe(searchOf(one.client, "t1"));
  expect(searchOf(other.client, "t1")).not.toBe(searchOf(one.client, "t1"));
});
