import { chatTask, task } from "../agents/test-fixtures";
import { missedChats } from "./missedChats";
import type { NoticeInput } from "./store";

const notice = (id: string): NoticeInput => ({ key: `agent:${id}`, id, kind: "agent", title: id, body: "" });

test("only the conversations of a connection that came back", () => {
  const added = [notice("a"), notice("c"), notice("gone")];
  const tasks = [task("a"), chatTask("c")];
  expect(missedChats(true, added, tasks)).toEqual([notice("c")]);
  expect(missedChats(false, added, tasks)).toEqual([]);
});
