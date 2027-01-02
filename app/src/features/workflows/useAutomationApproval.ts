import { hashKey } from "@tanstack/react-query";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { RpcError } from "../../rpc/client";
import type { AutomationGrant, AutomationRequest, WorkflowRun } from "../../rpc/gen/rpc";
import { mutationOptions, newAttempt, resultUncertain } from "../../rpc/mutationAttempt";
import { useRpcQuery } from "../../rpc/query";
import { beginEditorOperation } from "../../shell/editorQuit";
import { mainWindow } from "../../shell/mainWindow";
import { composing } from "../../workbench/input";
import type { Decision } from "./AutomationReview";
import { type AutomationDraft, automationRequest, phaseLabels, previewError } from "./automation";
import { problem } from "./model";
import { type AutomationData, grantQuery } from "./useAutomationData";

function remaining(d: Decision) {
  if (d.kind !== "approve") return Number.POSITIVE_INFINITY;
  const { request, observation, nowMs } = d.value;
  const { expiresMs, notBeforeMs, scope } = request;
  const reset = scope.type === "task" && scope.trigger.type === "usageReset" ? observation.point : expiresMs;
  const now = Math.max(Date.now(), nowMs + Math.max(0, Date.now() - d.at));
  return Math.min(expiresMs, notBeforeMs ?? expiresMs, reset) - now;
}

const ambiguous = (e: unknown) =>
  resultUncertain(e) || (e instanceof RpcError && ["internal", "workflows.unconfirmed"].includes(e.code));

type Lost = {
  kind: Decision["kind"];
  request: AutomationRequest;
  expect: string;
  runId: string;
  version: number;
  input: AutomationDraft;
};

export function useAutomationApproval(
  data: AutomationData,
  input: AutomationDraft,
  run: WorkflowRun | undefined,
  finished: () => void,
) {
  const { client, online, stamp } = data;
  const [prompt, ask] = useState<Decision>();
  const [notice, say] = useState("");
  const [confirmation, report] = useState("");
  const [lost, locate] = useState<Lost>();
  const [pending, set] = useState<"read" | "write">();
  const lock = useRef(false);
  const current = useRef<string | null>(stamp);
  const welcome = client.welcomeCount;
  const lookup = useRpcQuery("workflows.grants", grantQuery(lost?.runId ?? null), {
    enabled: !!lost,
    refetchOnMount: "always",
    staleTime: 0,
  });
  const recovered =
    lost &&
    online &&
    data.stable &&
    !lookup.isFetching &&
    !lookup.isError &&
    lookup.data?.items.find(
      (g) =>
        g.id === lost.request.id &&
        g.runId === lost.runId &&
        g.expect === lost.expect &&
        g.version > 0 &&
        g.version >= lost.version &&
        hashKey([g.request]) === hashKey([lost.request]),
    );
  useEffect(() => {
    if (!lost || !recovered) return;
    if (lost.kind === "approve") {
      // Preserve any edits made while waiting for this read.
      if (input === lost.input) finished();
      report("저장된 허용 내역에서 처리 결과를 확인했습니다.");
    } else if (recovered.phase === "armed") {
      say("철회를 확인하지 못했습니다. 아직 자동 실행이 허용 중입니다. 최신 내역에서 다시 철회할 수 있습니다.");
    } else if (recovered.version <= lost.version) {
      return;
    } else if (recovered.phase === "revoked") {
      report("저장된 허용 내역에서 철회를 확인했습니다.");
    } else {
      say("철회를 확인하지 못했습니다. 현재 상태 · " + phaseLabels[recovered.phase]);
    }
    locate(undefined);
  }, [lost, recovered, finished, input]);
  useLayoutEffect(() => {
    current.current = online ? stamp : null;
    return () => {
      current.current = null;
    };
  }, [stamp, online]);
  const decision = online && prompt?.stamp === stamp ? prompt : undefined;
  useEffect(() => {
    if (!prompt) return;
    const invalidate = (text: string) => {
      ask(undefined);
      say(text);
    };
    if (!online || prompt.stamp !== stamp) {
      invalidate("연결이나 대상이 바뀌었습니다. 다시 확인하세요.");
      return;
    }
    if (prompt.kind === "approve") {
      const timer = window.setTimeout(
        () => invalidate("검토한 시각이 지났습니다. 조건을 다시 확인하세요."),
        Math.max(0, remaining(prompt)),
      );
      return () => window.clearTimeout(timer);
    }
  }, [prompt, stamp, online]);
  const write = decision?.kind === "approve";
  const decisionReady =
    !!decision && !pending && remaining(decision) > 0 && (write ? data.ready && !lost : data.stable);
  const valid = () =>
    !lock.current &&
    mainWindow() &&
    !composing() &&
    client.state === "ready" &&
    welcome === client.welcomeCount &&
    current.current === stamp;
  function reset() {
    ask(undefined);
    say("");
    report("");
  }

  async function prepare() {
    if (!valid() || lost || !data.fresh(true)) return;
    const { request, error } = automationRequest(input, run, Date.now(), crypto.randomUUID());
    if (!request) {
      say(error ?? "입력을 확인하세요.");
      return;
    }
    const release = beginEditorOperation();
    if (!release) return;
    lock.current = true;
    set("read");
    reset();
    const at = Date.now();
    try {
      const value = await client.call("workflows.automation_preview", request);
      if (client.welcomeCount !== welcome || current.current !== stamp || !data.fresh(true) || composing()) {
        say("미리 보는 동안 대상이 바뀌었습니다. 다시 확인하세요.");
        return;
      }
      const binding = value.run.bindings[0];
      const issue =
        previewError(request, value, run) ??
        (request.scope.type === "task" &&
        (!data.target ||
          !binding ||
          binding.projectId !== data.target.projectId ||
          binding.path !== data.target.workdir ||
          binding.profile !== data.target.profile)
          ? "미리 본 내용이 요청과 다릅니다. 대화를 다시 확인하세요."
          : null);
      if (issue) say(issue);
      else ask({ kind: "approve", value, at, stamp });
    } catch (e) {
      if (
        e instanceof RpcError &&
        e.code === "workflows.not_ready" &&
        request.scope.type === "task" &&
        request.scope.trigger.type === "usageReset"
      )
        say("사용량 초기화 시각을 확인할 수 없습니다. 도구의 응답과 대화 상태를 확인하세요.");
      else say(problem(e));
    } finally {
      release();
      lock.current = false;
      set(undefined);
    }
  }

  function revoke(grant: AutomationGrant) {
    if (!valid() || !data.fresh(false) || grant.phase !== "armed" || !data.grants?.items.includes(grant)) return;
    reset();
    ask({ kind: "revoke", value: grant, stamp });
  }

  async function accept() {
    if (!decision || !valid() || !decisionReady || remaining(decision) <= 0 || !data.fresh(write)) return;
    const { request } = decision.value;
    const runId = request.scope.type === "task" ? request.id : request.scope.run;
    if (
      decision.kind === "revoke" &&
      !data.grants?.items.some(
        (g) => g.id === request.id && g.version === decision.value.version && g.phase === "armed",
      )
    )
      return;
    const release = beginEditorOperation();
    if (!release) return;
    lock.current = true;
    set("write");
    reset();
    try {
      const reply =
        decision.kind === "approve"
          ? await client.call(
              "workflows.grant",
              { request, expect: decision.value.expect },
              mutationOptions(client, newAttempt(client, request.id), false),
            )
          : await client.call(
              "workflows.revoke",
              { id: request.id, expect: decision.value.version },
              mutationOptions(client, newAttempt(client), false),
            );
      if (
        client.welcomeCount !== welcome ||
        client.state !== "ready" ||
        reply.id !== request.id ||
        reply.runId !== runId ||
        reply.expect !== decision.value.expect ||
        reply.version <= 0 ||
        hashKey([request]) !== hashKey([reply.request]) ||
        (decision.kind === "revoke" && (reply.phase !== "revoked" || reply.version <= decision.value.version))
      )
        throw new RpcError("result_unknown");
      report(write ? "검토한 범위에 한해 자동 실행을 허용했습니다." : "남은 허용을 철회했습니다.");
      if (write) finished();
    } catch (e) {
      if (ambiguous(e)) {
        locate({
          kind: decision.kind,
          request,
          runId,
          input,
          expect: decision.value.expect,
          version: decision.kind === "revoke" ? decision.value.version : 0,
        });
      } else say(problem(e));
    } finally {
      release();
      data.refresh();
      lock.current = false;
      set(undefined);
    }
  }
  return {
    prepare,
    decision,
    decisionReady,
    revoke,
    accept,
    reset,
    lost,
    notice,
    confirmation,
    pending,
    dismiss: () => ask(undefined),
    busy: () => lock.current,
  };
}
