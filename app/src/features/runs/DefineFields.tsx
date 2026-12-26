import type { ReactNode } from "react";
import type { Definition } from "../../rpc/gen/rpc";
import { Button, TextArea } from "../../ui";
import { KeyValueEditor } from "../../ui/KeyValueEditor";
import s from "./DefineDialog.module.css";
import type { DefinitionForm } from "./definition-form";
import { RunFolderField } from "./RunFolderField";
import { missedLabel, restartLabel } from "./runPresentation";

export interface FieldsProps {
  form: DefinitionForm;
  update: <K extends keyof DefinitionForm>(key: K, value: DefinitionForm[K]) => void;
}

export function Field({ label, children }: { label: string; children: ReactNode }) {
  return (
    <label className={s.field}>
      <span>{label}</span>
      {children}
    </label>
  );
}

/** What a task and a service run, and where. A personal one has a folder of its own instead of a project's places. */
export function ExecutionFields({
  form,
  update,
  personal,
  disabled,
}: FieldsProps & { personal: boolean; disabled: boolean }) {
  return (
    <>
      <Field label="명령">
        <TextArea value={form.command} onChange={(event) => update("command", event.target.value)} required />
      </Field>
      {personal ? (
        <RunFolderField path={form.cwd} onChange={(path) => update("cwd", path)} />
      ) : (
        <>
          <Field label="작업 폴더">
            <input
              value={form.cwd}
              onChange={(event) => update("cwd", event.target.value)}
              placeholder="비우면 프로젝트 폴더"
            />
          </Field>
          <Field label="실행 대상">
            <select
              value={form.target}
              onChange={(event) => update("target", event.target.value as DefinitionForm["target"])}
            >
              <option value="linux">WSL</option>
              <option value="windows">Windows</option>
            </select>
          </Field>
          <Field label="작업 폴더 참조">
            <input value={form.worktree} onChange={(event) => update("worktree", event.target.value)} />
          </Field>
        </>
      )}
      <KeyValueEditor value={form.env} onChange={(value) => update("env", value)} disabled={disabled} />
      <Field label="비밀 참조">
        <input
          value={form.secrets}
          onChange={(event) => update("secrets", event.target.value)}
          placeholder="비밀 이름을 쉼표로 구분"
        />
      </Field>
      <fieldset className={s.folder}>
        <legend>선행 작업·서비스</legend>
        {form.dependencies.map((id, index) => (
          <div className={s.dependency} key={index}>
            <Field label={`선행 작업·서비스 ${index + 1}`}>
              <input
                required
                value={id}
                onChange={(event) => update("dependencies", form.dependencies.with(index, event.target.value))}
              />
            </Field>
            <Button
              size="sm"
              aria-label={`선행 작업·서비스 ${index + 1} 제거`}
              onClick={() =>
                update(
                  "dependencies",
                  form.dependencies.filter((_, i) => i !== index),
                )
              }
            >
              제거
            </Button>
          </div>
        ))}
        <Button size="sm" onClick={() => update("dependencies", [...form.dependencies, ""])}>
          선행 작업·서비스 추가
        </Button>
      </fieldset>
      {form.kind === "service" && <ServiceFields form={form} update={update} />}
    </>
  );
}

export function ScheduleFields({ form, update, definitions }: FieldsProps & { definitions: Definition[] }) {
  return (
    <>
      <Field label="예약할 작업">
        <select required value={form.task} onChange={(event) => update("task", event.target.value)}>
          <option value="">작업 선택</option>
          {form.task && !definitions.some(({ def }) => def.kind === "task" && def.id === form.task) && (
            <option value={form.task}>{form.task}</option>
          )}
          {definitions
            .filter(({ def }) => def.kind === "task")
            .map(({ def }) => (
              <option key={def.id} value={def.id}>
                {def.id}
              </option>
            ))}
        </select>
      </Field>
      <Field label="예약 식">
        <input
          value={form.cron}
          onChange={(event) => update("cron", event.target.value)}
          placeholder="0 9 * * *"
          required
        />
      </Field>
      <Field label="시간대">
        <input
          value={form.tz}
          onChange={(event) => update("tz", event.target.value)}
          placeholder="예: Asia/Seoul (비우면 시스템 시간대)"
        />
      </Field>
      <Field label="놓친 예약">
        <select
          value={form.missed}
          onChange={(event) => update("missed", event.target.value as DefinitionForm["missed"])}
        >
          <Options labels={missedLabel} />
        </select>
      </Field>
    </>
  );
}

const Options = ({ labels }: { labels: Record<string, string> }) =>
  Object.entries(labels).map(([value, label]) => (
    <option key={value} value={value}>
      {label}
    </option>
  ));

function ServiceFields({ form, update }: FieldsProps) {
  return (
    <>
      <Field label="재시작 정책">
        <select
          value={form.restart}
          onChange={(event) => update("restart", event.target.value as DefinitionForm["restart"])}
        >
          <Options labels={restartLabel} />
        </select>
      </Field>
      <Field label="포트">
        <input value={form.ports} onChange={(event) => update("ports", event.target.value)} placeholder="3000, 8080" />
      </Field>
      {(
        [
          ["restartSec", "재시작 대기 (초)"],
          ["burst", "재시작 한도 (회)"],
          ["intervalSec", "한도 구간 (초)"],
          ["readyTimeoutSec", "준비 대기 (초)"],
        ] as const
      ).map(([key, label]) => (
        <Field label={label} key={key}>
          <input
            type="number"
            min="0"
            max="4294967295"
            step="1"
            required
            value={form[key]}
            onChange={(event) => update(key, event.target.value)}
          />
        </Field>
      ))}
    </>
  );
}
