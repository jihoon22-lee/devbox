import { act, renderHook } from "@testing-library/react";
import { openTarget } from "../../../workbench/open";
import { resetWorkbench } from "../../../workbench/store";
import { useNotifications } from "../../notifications/store";
import { askForRequest, requestHandled, useRequested } from "./requested";

const notice = (id: string, request?: number) =>
  useNotifications
    .getState()
    .push({ key: `agent:${id}`, id, kind: "agent", title: "같은 제목", body: "승인", request });
const requested = (task: string) => renderHook(() => useRequested(task)).result;

beforeEach(() => {
  resetWorkbench();
  useNotifications.getState().clear();
  for (const id of ["a", "b"]) openTarget({ kind: "agent", id });
});

test("a notice is asked for by its task, and each time anew", () => {
  notice("a", 3);
  notice("b", 0);
  const [a, b] = [requested("a"), requested("b")];
  act(() => askForRequest("a"));
  expect(a.current?.position).toBe(3);
  expect(b.current).toBeUndefined();
  const first = a.current!;
  act(() => askForRequest("a"));
  expect(a.current?.position).toBe(3);
  expect(a.current?.version).not.toBe(first.version);
  // What was asked for meanwhile is still to be done.
  act(() => requestHandled("a", first.version));
  expect(a.current).toBeDefined();
  act(() => requestHandled("a", a.current!.version));
  expect(a.current).toBeUndefined();
  act(() => askForRequest("b"));
  expect(b.current?.position).toBe(0);
  act(() => requestHandled("b", b.current!.version));
});

test("a notice without a request, or of a task that got no tab, asks for nothing", () => {
  notice("a");
  notice("elsewhere", 4);
  const [a, gone, elsewhere] = [requested("a"), requested("gone"), requested("elsewhere")];
  act(() => {
    askForRequest("a");
    askForRequest("gone");
    askForRequest("elsewhere");
  });
  expect([a.current, gone.current, elsewhere.current]).toEqual([undefined, undefined, undefined]);
});

test("a later notice of the task without a request takes back what was asked for", () => {
  notice("a", 3);
  const a = requested("a");
  act(() => askForRequest("a"));
  notice("a");
  act(() => askForRequest("a"));
  expect(a.current).toBeUndefined();
});
