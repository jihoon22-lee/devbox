import { useLayoutEffect, useRef, useState } from "react";
import type { AgentConnection, SaveConnection } from "../../rpc/gen/rpc";
import { useRpcQuery } from "../../rpc/query";
import { useRpcSession } from "../../rpc/RpcProvider";
import { useEditorDraft } from "../../shell/editorQuit";
import { Button } from "../../ui";
import { composing } from "../../workbench/input";
import { shown } from "../agents/chat/unseen";
import s from "./ConnectionEditor.module.css";
import { type Config, previewOf } from "./ConnectionEditorConfig";

type Props = {
  current: AgentConnection | null;
  disabled: boolean;
  unverified?: boolean;
  onSave: (p: SaveConnection) => Promise<boolean>;
  onModified?: (modified: boolean) => void;
  onClose: (saved: boolean) => void;
};

const empty: Config = { name: "", protocol: "a2a", endpoint: "", cardUrl: null, secretRef: null, write: false };

function scope(config: Config) {
  if (config.protocol === "agUi") {
    return config.write ? "연결 확인과 작업 시작, 이어서 하기를 허용합니다." : "연결 확인만 허용합니다.";
  }
  return config.write
    ? "카드와 작업 조회 외에 서버가 지원하는 작업 전송, 이어서 하기, 취소도 허용합니다."
    : "카드 확인과 작업 목록, 결과 조회만 허용합니다.";
}

function Summary({ config, version }: { config: Config; version: number }) {
  const heading = useRef<HTMLHeadingElement>(null);
  useLayoutEffect(() => heading.current?.focus(), []);
  return (
    <section aria-label="저장할 연결" className={s.summary}>
      <h3 ref={heading} tabIndex={-1}>
        저장할 연결
      </h3>
      <dl>
        <dt>연결 이름</dt>
        <dd>{shown(config.name)}</dd>
        <dt>기준 버전</dt>
        <dd>{version || "새 연결"}</dd>
        <dt>연결 방식</dt>
        <dd>{config.protocol === "a2a" ? "A2A" : "AG-UI"}</dd>
        <dt>요청 URL</dt>
        <dd dir="ltr">{config.endpoint}</dd>
        {config.cardUrl && (
          <>
            <dt>에이전트 카드 URL</dt>
            <dd dir="ltr">{config.cardUrl}</dd>
          </>
        )}
        <dt>인증에 사용할 비밀 이름</dt>
        <dd>{config.secretRef || "사용 안 함"}</dd>
        <dt>권한</dt>
        <dd>{config.write ? "쓰기 허용" : "읽기 전용"}</dd>
      </dl>
      <p>{scope(config)}</p>
      {config.secretRef && (
        <p className={s.warning}>
          연결 확인{config.cardUrl ? "과 카드 조회" : ""}을 포함해 위 서버에 요청할 때 선택한 비밀을 인증에 사용합니다.
        </p>
      )}
      <p>지금은 설정만 저장합니다. 저장한 뒤 연결을 확인하세요.</p>
      {version > 0 && <p>버전이 바뀌면 이전 버전에서 시작한 작업은 이 연결로 이어서 할 수 없습니다.</p>}
    </section>
  );
}

export function ConnectionEditor({ current, disabled, unverified, onSave, onModified, onClose }: Props) {
  const { client, generation, state, restoring } = useRpcSession();
  const secrets = useRpcQuery("secrets.list", {}, { refetchOnMount: "always" });
  const [initial] = useState(current);
  const [id] = useState(() => current?.id ?? crypto.randomUUID());
  const [draft, setDraft] = useState<Config>(initial?.config ?? empty);
  const modified = JSON.stringify(draft) !== JSON.stringify(initial?.config ?? empty);
  useEditorDraft("외부 에이전트 연결", modified ? draft : undefined);
  useLayoutEffect(() => onModified?.(modified), [modified, onModified]);
  const [cleared, setCleared] = useState(false);
  const [confirmation, confirm] = useState<string>();
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  const saving = useRef(false);
  const mounted = useRef(true);
  useLayoutEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  const version = initial?.version ?? 0;
  const changed =
    initial?.id !== current?.id ||
    initial?.version !== current?.version ||
    JSON.stringify(initial?.config) !== JSON.stringify(current?.config);
  const unavailable = unverified || (!!current && (current.archived || !current.config.endpoint));
  const blocked = disabled || unavailable || changed || state !== "ready" || restoring;
  const names = secrets.data ?? [];
  const registered = names.find((item) => item.name === draft.secretRef);
  const missing = draft.secretRef && (secrets.error || secrets.isFetching || !registered?.hasValue);
  const { config, error } = previewOf(draft);
  const valid = !blocked && !missing && !!config;
  const revision = JSON.stringify([generation, client.welcomeCount, config]);
  const reviewing = !!config && confirmation === revision;
  if (confirmation && (!valid || !reviewing) && !busy) confirm(undefined);

  function target(change: Partial<Pick<Config, "endpoint" | "cardUrl" | "protocol">>) {
    // Permissions and the chosen bearer belong to the reviewed destination only.
    if (draft.secretRef || draft.write) setCleared(true);
    setDraft({ ...draft, ...change, secretRef: null, write: false });
  }

  async function save() {
    if (!reviewing || !config || !valid || composing() || saving.current || client.state !== "ready") return;
    saving.current = true;
    setBusy(true);
    let saved = false;
    try {
      saved = await onSave({ id, expect: version, config });
    } catch {
      // A lost response cannot tell us whether a save committed. Never resubmit automatically.
    } finally {
      saving.current = false;
      if (mounted.current) {
        setBusy(false);
        confirm(undefined);
        setFailed(!saved);
        if (saved) onClose(true);
      }
    }
  }

  if (unavailable) {
    return (
      <div className={s.stack}>
        <p role="alert">
          {unverified
            ? "편집할 연결을 확인할 수 없습니다."
            : "삭제되었거나 주소를 볼 수 없는 연결입니다. 비밀 저장소와 연결 목록을 확인하세요."}
        </p>
        <Button disabled={busy} onClick={() => onClose(false)}>
          편집 취소
        </Button>
      </div>
    );
  }
  return (
    <div className={s.stack}>
      <h2>{initial ? "연결 편집" : "새 연결"}</h2>
      {changed && <p role="alert">연결 정보가 바뀌었습니다. 입력을 확인한 뒤 편집을 취소하고 다시 여세요.</p>}
      {failed && <p role="alert">저장 결과를 확인하지 못했습니다. 다시 시도하기 전에 연결 목록을 확인하세요.</p>}
      {reviewing ? (
        <Summary config={config} version={version} />
      ) : (
        <>
          <fieldset className={s.fields} disabled={blocked || busy} aria-label="연결 설정">
            <div className={s.pair}>
              <label>
                연결 이름
                <input value={draft.name} onChange={(e) => setDraft({ ...draft, name: e.target.value })} />
              </label>
              <label>
                연결 방식
                <select
                  value={draft.protocol}
                  onChange={(e) => target({ protocol: e.target.value === "agUi" ? "agUi" : "a2a", cardUrl: null })}
                >
                  <option value="a2a">A2A</option>
                  <option value="agUi">AG-UI</option>
                </select>
              </label>
            </div>
            <label>
              요청 URL
              <input
                value={draft.endpoint}
                autoComplete="off"
                dir="ltr"
                spellCheck={false}
                placeholder="https://example.com/agent"
                onChange={(e) => target({ endpoint: e.target.value })}
              />
            </label>
            <small>
              HTTPS 주소를 입력하세요. HTTP는 이 컴퓨터의 로컬 주소에만 사용할 수 있습니다. 주소에 인증 정보나 쿼리, #을
              넣지 마세요.
            </small>
            {draft.protocol === "a2a" && (
              <label>
                에이전트 카드 URL
                <input
                  value={draft.cardUrl ?? ""}
                  autoComplete="off"
                  dir="ltr"
                  spellCheck={false}
                  placeholder="비워 두면 같은 서버의 /.well-known/agent-card.json"
                  onChange={(e) => target({ cardUrl: e.target.value || null })}
                />
              </label>
            )}
            <label>
              인증에 사용할 비밀 이름
              <select
                value={draft.secretRef ?? ""}
                onChange={(e) => setDraft({ ...draft, secretRef: e.target.value || null })}
              >
                <option value="">사용 안 함</option>
                {draft.secretRef && !registered && (
                  <option disabled value={draft.secretRef}>
                    {shown(draft.secretRef)} · 확인 필요
                  </option>
                )}
                {names.map(({ name, hasValue }) => (
                  <option key={name} value={name} disabled={!hasValue}>
                    {shown(name)}
                    {!hasValue && " · 값 없음"}
                  </option>
                ))}
              </select>
            </label>
            <small>인증이 필요하면 설정의 비밀 저장소에 등록한 Bearer 토큰 이름을 선택하세요.</small>
            {(secrets.error || (missing && !secrets.isFetching)) && (
              <div className={s.line}>
                <p role="status">비밀 이름과 값의 등록 여부를 확인하세요.</p>
                <Button size="sm" disabled={secrets.isFetching} onClick={() => void secrets.refetch()}>
                  이름 다시 읽기
                </Button>
              </div>
            )}
            <label className={s.line}>
              <input
                type="checkbox"
                checked={draft.write}
                onChange={(e) => setDraft({ ...draft, write: e.target.checked })}
              />
              쓰기 허용
            </label>
            <small>{scope(draft)}</small>
            {cleared && <p role="status">연결 대상이 바뀌어 비밀 이름과 쓰기 권한을 초기화했습니다.</p>}
          </fieldset>
          {error && draft.name && draft.endpoint && <p role="status">{error}</p>}
        </>
      )}
      <div className={s.line}>
        <Button disabled={busy} onClick={() => onClose(false)}>
          편집 취소
        </Button>
        {reviewing ? (
          <>
            <Button disabled={busy} onClick={() => confirm(undefined)}>
              다시 편집
            </Button>
            <Button variant="primary" disabled={!valid || busy} onClick={() => void save()}>
              연결 저장
            </Button>
          </>
        ) : (
          <Button
            variant="primary"
            disabled={!valid || busy}
            onClick={() => {
              if (composing() || !valid) return;
              setFailed(false);
              confirm(revision);
            }}
          >
            저장 내용 확인
          </Button>
        )}
      </div>
    </div>
  );
}
