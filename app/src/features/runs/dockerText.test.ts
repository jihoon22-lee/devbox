import { RpcError } from "../../rpc/client";
import type { ContainersResult } from "../../rpc/gen/rpc";
import {
  containerActions,
  containerFilterState,
  containerStateLabel,
  dockerState,
  dockerText,
  hostPorts,
} from "./dockerText";

const answer = (over: Partial<ContainersResult> = {}): ContainersResult => ({
  available: true,
  items: [],
  projectsUnavailable: false,
  ...over,
});

test("each answer of runtime.containers is one Docker state", () => {
  expect(dockerState(answer())).toBe("read");
  expect(dockerState(answer({ available: false, reason: "cliMissing" }))).toBe("notInstalled");
  expect(dockerState(answer({ available: false, reason: "daemonUnavailable" }))).toBe("notAnswering");
  expect(dockerState(undefined, new RpcError("runtime.container_timeout"))).toBe("tooSlow");
  expect(dockerState(undefined, new RpcError("internal"))).toBe("unreadable");
  // A failed read says so even while the rows of an earlier one are at hand.
  expect(dockerState(answer(), new RpcError("runtime.container_timeout"))).toBe("tooSlow");
});

test("the texts of the states that are not read", () => {
  expect(dockerText).toEqual({
    notInstalled: { title: "Docker가 설치되어 있지 않습니다." },
    notAnswering: {
      title: "Docker가 답하지 않습니다.",
      action: "Docker Desktop이 켜져 있는지, 이 배포판의 WSL 연동이 켜져 있는지 확인하세요.",
    },
    tooSlow: { title: "Docker가 3초 안에 답하지 않았습니다." },
    unreadable: { title: "컨테이너를 읽지 못했습니다." },
  });
});

test.each([
  ["running", "실행 중", false, true, true],
  ["restarting", "재시작 중", false, true, true],
  ["paused", "일시중지됨", false, true, true],
  ["exited", "중지됨", true, false, true],
  ["created", "생성됨", true, false, true],
  ["dead", "문제 있음", false, false, false],
  ["removing", "지우는 중", false, false, false],
  ["hibernating", "hibernating", false, false, false],
])("%s is shown as %s with its buttons", (state, label, start, stop, restart) => {
  expect(containerStateLabel(state)).toBe(label);
  expect(containerActions(state)).toEqual({ start, stop, restart });
});

test.each([
  ["running", "Up 2 hours", "live"],
  ["restarting", "Restarting (1) 2 seconds ago", "live"],
  ["paused", "Up 2 hours (Paused)", "live"],
  ["exited", "Exited (0) 1 minute ago", "other"],
  ["exited", "Exited (137) 1 minute ago", "failed"],
  ["created", "Created", "other"],
  ["dead", "Dead", "failed"],
  ["removing", "Removal In Progress", "other"],
])("the state filter of %s with status %s is %s", (state, status, expected) => {
  expect(containerFilterState({ state, status })).toBe(expected);
});

test("only the published host ports are listed, three at most", () => {
  expect(hostPorts("0.0.0.0:8080->80/tcp, [::]:8080->80/tcp, 5432/tcp")).toBe("포트 8080");
  expect(hostPorts("0.0.0.0:3000-3002->3000-3002/tcp, :::9000->9000/udp")).toBe("포트 3000-3002, 9000");
  expect(hostPorts("0.0.0.0:1->1/tcp, 0.0.0.0:2->2/tcp, 0.0.0.0:3->3/tcp, 0.0.0.0:4->4/tcp")).toBe(
    "포트 1, 2, 3 외 1개",
  );
  expect(hostPorts("80/tcp")).toBeUndefined();
  expect(hostPorts("")).toBeUndefined();
});
