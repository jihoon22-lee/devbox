import { useId, useState } from "react";
import type { InvalidRule, PrivacyRules, RuleField, RuleProblem } from "../../rpc/gen/rpc";
import { messageText } from "../../rpc/messages";
import { useRpcMutation, useRpcQuery } from "../../rpc/query";
import { useRpcSession } from "../../rpc/RpcProvider";
import { Button } from "../../ui";
import { useKept } from "../../workbench/kept";

const FIELDS: { key: RuleField; label: string }[] = [
  { key: "excludedProcesses", label: "제외할 앱 이름" },
  { key: "excludedTitlePatterns", label: "제목 제외 정규식" },
  { key: "redactTitlePatterns", label: "제목 가림 정규식" },
];
const PROBLEMS: Record<RuleProblem, string> = {
  empty: "내용을 입력하세요.",
  too_long: "512자 이하로 입력하세요.",
  too_many: "규칙은 목록마다 64개까지 넣을 수 있습니다.",
  syntax: "정규식 문법을 확인하세요.",
};
export function RulesEditor() {
  const uid = useId();
  const { state } = useRpcSession();
  const query = useRpcQuery("activity.rules", {});
  const save = useRpcMutation("activity.set_rules");
  // Made by the first edit; until then what was read is shown.
  const [draft, setDraft] = useKept<{ rules: PrivacyRules; idle: string } | undefined>("rules.draft", undefined);
  const [validation, setValidation] = useState<string>();
  const read = query.data && { rules: query.data.rules, idle: String(query.data.idleThresholdMs / 60000) };
  const shown = draft ?? read;
  const rules = shown?.rules;
  const idle = shown?.idle ?? "";
  const edit = (next: PrivacyRules) => {
    setDraft({ rules: next, idle });
    save.reset();
  };
  const detail = save.error?.detail as { problems?: InvalidRule[] } | undefined;
  const problems =
    save.error?.code === "activity.invalid_rules" && Array.isArray(detail?.problems) ? detail.problems : [];
  // After the await, not a callback of `mutate`: that one is not called once the tab is hidden.
  const submit = async () => {
    if (!rules) return;
    const minutes = Number(idle);
    if (!Number.isFinite(minutes) || minutes < 1 || minutes > 1440) {
      setValidation("유휴 시간은 1분부터 1440분까지 입력하세요.");
      return;
    }
    setValidation(undefined);
    const sent = draft;
    try {
      await save.mutateAsync({ rules, idleThresholdMs: Math.round(minutes * 60000) });
    } catch {
      return;
    }
    // Read first, so that the old rules do not show in between.
    if (!(await query.refetch()).isError) setDraft((now) => (now === sent ? undefined : now));
  };
  const error = save.error ?? query.error;
  // The rules shown are not the user's, so a save would overwrite what the file holds.
  const unreadable = query.data?.readable === false;
  return (
    <section aria-label="활동 개인정보 규칙">
      <h3>개인정보 규칙</h3>
      <p>제외할 앱은 기록하지 않습니다. 제목 제외는 제목만 비우고, 제목 가림은 일치한 부분을 가립니다.</p>
      {!rules && !query.error && <p role="status">규칙을 불러오는 중…</p>}
      {unreadable && (
        <p role="alert">
          설정 파일의 [activity]를 읽지 못해 활동 기록을 껐습니다. 여기서 저장하면 파일에 적은 규칙을 덮어쓰므로 저장할
          수 없습니다. 그 파일을 직접 고친 뒤 설정 → 앱 진단 → [다시 설정]을 눌러 주세요.
        </p>
      )}
      {!unreadable && query.data?.localOverride && (
        <p role="status">
          config.local.toml에 [activity]가 있어 config.toml보다 우선합니다. 여기서 저장한 규칙은 config.toml에
          기록되므로, 다음 시작에도 유지하려면 config.local.toml의 [activity]를 직접 수정하거나 제거해 주세요.
        </p>
      )}
      {rules && (
        <>
          <label>
            <input
              type="checkbox"
              checked={rules.maskAllTitles}
              disabled={save.isPending}
              onChange={(event) => edit({ ...rules, maskAllTitles: event.target.checked })}
            />
            모든 창 제목 숨기기
          </label>
          {FIELDS.map(({ key, label }) => (
            <fieldset key={key} disabled={save.isPending}>
              <legend>{label}</legend>
              {rules[key].map((value, index) => {
                const problem = problems.find((p) => p.field === key && p.index === index);
                const id = `${uid}-${key}-${index}`;
                return (
                  <div key={id}>
                    <label htmlFor={id}>
                      {label} {index + 1}
                    </label>
                    <input
                      id={id}
                      value={value}
                      aria-invalid={!!problem}
                      aria-describedby={problem ? `${id}-error` : undefined}
                      onChange={(event) =>
                        edit({
                          ...rules,
                          [key]: rules[key].map((old, at) => (at === index ? event.target.value : old)),
                        })
                      }
                    />
                    <Button onClick={() => edit({ ...rules, [key]: rules[key].filter((_, at) => at !== index) })}>
                      삭제: {label} {index + 1}
                    </Button>
                    {problem && (
                      <p id={`${id}-error`} role="alert">
                        {PROBLEMS[problem.problem]}
                      </p>
                    )}
                  </div>
                );
              })}
              <Button disabled={rules[key].length >= 64} onClick={() => edit({ ...rules, [key]: [...rules[key], ""] })}>
                {label} 추가
              </Button>
            </fieldset>
          ))}
          <label>
            유휴로 전환할 시간(분){" "}
            <input
              type="number"
              min={1}
              max={1440}
              value={idle}
              disabled={save.isPending}
              onChange={(event) => {
                if (rules) setDraft({ rules, idle: event.target.value });
              }}
            />
          </label>
          <Button disabled={save.isPending || state !== "ready" || unreadable} onClick={() => void submit()}>
            {save.isPending ? "저장 중…" : "개인정보 규칙 저장"}
          </Button>
          {save.isSuccess && <p role="status">개인정보 규칙을 저장했습니다.</p>}
        </>
      )}
      {validation && <p role="alert">{validation}</p>}
      {error && !problems.length && (
        <p role="alert">
          {messageText(error.code, error.detail, error.diagnosticId)}{" "}
          {!rules && <Button onClick={() => void query.refetch()}>다시 시도</Button>}
        </p>
      )}
    </section>
  );
}
