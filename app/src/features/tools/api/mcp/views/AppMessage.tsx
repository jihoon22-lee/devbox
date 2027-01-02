import { useId, useLayoutEffect, useRef, useState } from "react";
import type { AgentsList, AgentTask } from "../../../../../rpc/gen/rpc";
import { useRpcQuery } from "../../../../../rpc/query";
import { useRpcSession } from "../../../../../rpc/RpcProvider";
import { isInvalidationPending } from "../../../../../rpc/revisions";
import { Button, Select } from "../../../../../ui";
import { composing } from "../../../../../workbench/input";
import { confirmDraft, type Preview, previewDraft } from "../../../../agents/structured/draft";
import { visibleTrustText as show } from "../../../../projects/visibleTrustText";
import s from "./View.module.css";

const params = { includeClosedHours: 24 };
const listKey = ["agents.list", params];
type Chat = AgentTask & { chat: NonNullable<AgentTask["chat"]> };
const open = (task: AgentTask): task is Chat => task.mode === "chat" && !!task.chat && task.state !== "closed";
const optionValue = (task: Chat) => JSON.stringify([task.id, task.chat.generation]);

function recipientOptions(chats: Chat[]) {
  const counts = new Map<string, number>();
  const rows = chats.map((task) => {
    const label = [task.title, task.profile, task.workdir].map(show).join(" · ");
    // Compare what the control displays, but keep the original Korean text in the label.
    const key = label
      .normalize("NFC")
      .replace(/[ \t\n\r]+/g, " ")
      .trim();
    counts.set(key, (counts.get(key) ?? 0) + 1);
    return { task, key, label };
  });
  return rows.map(({ task, key, label }) => {
    const duplicate = counts.get(key) !== 1;
    return { value: optionValue(task), label: duplicate ? label + " · " + show(task.id) : label, duplicate };
  });
}

function recipient(items: AgentTask[], chosen: Chat) {
  const matches = items.filter((task) => task.id === chosen.id);
  const task = matches[0];
  return matches.length === 1 &&
    task &&
    open(task) &&
    task.chat.generation === chosen.chat.generation &&
    task.workdir === chosen.workdir &&
    task.projectId === chosen.projectId &&
    task.title === chosen.title &&
    task.profile === chosen.profile
    ? task
    : undefined;
}

export function AppMessage({
  text,
  live,
  decide,
}: {
  text: string;
  live: () => boolean;
  decide: (allow: boolean) => void;
}) {
  const { client, state, qc } = useRpcSession();
  const list = useRpcQuery("agents.list", params, { refetchOnMount: "always" });
  const chats = list.data?.items.filter(open) ?? [];
  const options = recipientOptions(chats);
  const picker = useId();
  const [choice, choose] = useState<{ task: Chat; welcome: number; duplicate: boolean }>();
  const target = choice && choice.welcome === client.welcomeCount ? recipient(chats, choice.task) : undefined;
  const selected = target ? optionValue(target) : "";
  const showId = choice?.duplicate || options.some((option) => option.value === selected && option.duplicate);
  const active = useRef(choice);
  const [checked, set] = useState<Preview>();
  const [busy, setBusy] = useState(false);
  const [issue, say] = useState("");
  const lock = useRef(false);
  const mounted = useRef(true);
  useLayoutEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  useLayoutEffect(() => {
    active.current = choice;
    if (choice && !target) {
      active.current = undefined;
      choose(undefined);
      set(undefined);
      say("선택한 대화가 바뀌었습니다. 대화를 다시 선택하세요.");
    }
  }, [choice, target]);
  const current = () => mounted.current && live() && !composing();
  const ready = !busy && state === "ready" && !list.isError && !list.isFetching;
  const allowed = ready && !!target;
  // The list can change before React repaints, including while waiting for the draft lock.
  function stillChosen() {
    if (
      !current() ||
      !choice ||
      choice !== active.current ||
      client.state !== "ready" ||
      choice.welcome !== client.welcomeCount
    )
      return false;
    const latest = qc.getQueryState<AgentsList>(listKey);
    return (
      latest?.status === "success" &&
      latest.fetchStatus === "idle" &&
      !latest.isInvalidated &&
      !isInvalidationPending(qc, listKey) &&
      !!recipient(latest.data?.items ?? [], choice.task)
    );
  }
  const input = JSON.stringify({ source: "MCP 앱에서 제안한 메시지", content: text });
  async function review() {
    if (!allowed || lock.current || !target || !stillChosen()) return;
    lock.current = true;
    setBusy(true);
    say("");
    try {
      if (checked) {
        const status = await confirmDraft(client, checked, input, stillChosen);
        if (status === "added" && current()) {
          decide(true);
          return;
        }
        if (current()) {
          set(undefined);
          say("초안 또는 대상이 바뀌었습니다. 다시 확인하세요.");
        }
      } else {
        const preview = await previewDraft(
          client,
          { id: target.id, generation: target.chat.generation, workdir: target.workdir },
          input,
        );
        if (
          stillChosen() &&
          preview.title === target.title &&
          preview.profile === target.profile &&
          preview.project === target.projectId
        ) {
          set(preview);
        } else if (current()) {
          choose(undefined);
          say("선택한 대화가 바뀌었습니다. 대화를 다시 선택하세요.");
        }
      }
    } catch {
      if (current()) {
        set(undefined);
        say("대화, 입력 크기와 비밀 가림 상태를 확인하세요.");
      }
    } finally {
      lock.current = false;
      if (mounted.current) setBusy(false);
    }
  }
  return (
    <section className={s.review} aria-label="대화 초안 제안">
      <h3>앱이 대화에 추가할 메시지를 제안했습니다</h3>
      <p>선택한 대화에 초안으로만 추가합니다. 기존 지시는 유지되며 모델 호출은 직접 시작합니다.</p>
      {checked ? (
        <>
          <p>
            {show(checked.title)} · {show(checked.profile)} · {show(checked.permission)}
            {showId && " · " + show(checked.target.id)}
          </p>
          <p>
            {show(checked.target.workdir)} · 가린 곳 {checked.count}개
          </p>
          <pre>{checked.text}</pre>
          <Button
            disabled={busy}
            onClick={() => {
              set(undefined);
              choose(undefined);
            }}
          >
            대화 다시 선택
          </Button>
        </>
      ) : (
        <>
          <p>
            제안한 메시지 {text.length.toLocaleString("ko-KR")}자 · 대화를 선택하면 비밀 값을 가린 내용을 미리 볼 수
            있습니다.
          </p>
          <div className={s.recipient}>
            <label htmlFor={picker}>초안을 받을 대화</label>
            <Select
              id={picker}
              label="초안을 받을 대화"
              placeholder="대화 선택"
              value={selected}
              disabled={!ready || !chats.length}
              options={options}
              onChange={(value) => {
                if (!ready || lock.current || !current()) return;
                const index = options.findIndex((item) => item.value === value);
                const task = chats[index];
                if (!task) return;
                choose({ task, welcome: client.welcomeCount, duplicate: options[index]!.duplicate });
                say("");
              }}
            />
          </div>
          {list.isError ? (
            <p role="alert">대화를 조회하지 못했습니다.</p>
          ) : list.data && !chats.length ? (
            <p>열려 있는 대화가 없습니다.</p>
          ) : null}
        </>
      )}
      {issue && <p role="alert">{issue}</p>}
      <div className={s.controls}>
        <Button
          disabled={busy}
          onClick={() => {
            if (current()) decide(false);
          }}
        >
          거절
        </Button>
        <Button variant="primary" disabled={!allowed} onClick={() => void review()}>
          {checked ? "검토한 내용만 초안에 추가" : "초안 미리 보기"}
        </Button>
      </div>
    </section>
  );
}
