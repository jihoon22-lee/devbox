import type { ChatSupport, Support, SupportItem } from "../../../rpc/gen/rpc";
import s from "../Agents.module.css";

const NAMES: Record<SupportItem, string> = {
  approval: "승인",
  question: "질문",
  interrupt: "중단",
  steer: "실행 중 지시",
  resume: "재개",
  history: "이력 조회",
  commands: "명령 목록",
  context: "문맥 크기",
  compact: "압축",
  work: "남은 작업 확인",
  delegation: "위임",
};

/**
 * What a conversation with this tool cannot do or has not been seen to do. It blocks nothing. A tool the user
 * registered is known only from what it told: its name, its version and what it can do.
 */
export function ToolFacts({
  support,
  registered = false,
}: {
  support: Extract<ChatSupport, { state: "ready" }>;
  registered?: boolean;
}) {
  const named = (value: Support) => support.support.filter(([, has]) => has === value).map(([item]) => NAMES[item]);
  const yes = named("yes");
  const no = named("no");
  const unknown = named("unknown");
  if (!support.models) unknown.push("모델 목록");
  const { name, version, worked } = support;
  return (
    <div className={s.facts}>
      {registered && name && <p>도구가 밝힌 이름과 버전: {version ? `${name} ${version}` : name}</p>}
      {registered && !name && version && <p>도구가 밝힌 버전: {version}</p>}
      {registered && yes.length > 0 && <p>도구가 밝힌 기능: {yes.join(", ")}</p>}
      {no.length > 0 && <p>안 되는 것: {no.join(", ")}</p>}
      {unknown.length > 0 && <p>확인 필요: {unknown.join(", ")}</p>}
      <p>
        {version && worked === version
          ? `이 PC에서 대화를 확인한 버전: ${version}`
          : "이 버전으로 대화한 적이 없습니다"}
      </p>
    </div>
  );
}
