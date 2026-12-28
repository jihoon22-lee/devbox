import { ConfirmDialog } from "../../ui";

export type SecretChange = (
  | { method: "secrets.set" | "secrets.delete"; name: string }
  | { method: "secrets.reset"; name?: never }
) & { startNew?: string };

function wording(change: SecretChange) {
  switch (change.method) {
    case "secrets.set":
      return {
        title: "빈 값 저장",
        body: `${change.name}에 빈 값을 저장합니다. 이 PC에 저장된 기존 값이 있으면 덮어씁니다. 되돌릴 수 없습니다.`,
        label: "빈 값 저장",
      };
    case "secrets.delete":
      return {
        title: "비밀 값 삭제",
        body: `${change.name}의 이 PC 값을 삭제합니다. 이름은 유지됩니다. 되돌릴 수 없습니다.`,
        label: "삭제",
      };
    case "secrets.reset":
      return {
        title: "비밀 다시 입력",
        body: "이 PC에 저장된 모든 비밀 값을 삭제하고 새 키를 만듭니다. 이름 목록은 유지되며 값은 다시 입력해야 합니다. 되돌릴 수 없습니다.",
        label: "모든 값 초기화",
      };
  }
}

export function SecretConfirmation({
  change,
  disabled,
  pending,
  onConfirm,
  onCancel,
}: {
  change: SecretChange;
  disabled: boolean;
  pending: boolean;
  onConfirm(): void;
  onCancel(): void;
}) {
  const { title, body, label } = wording(change);
  return (
    <ConfirmDialog
      open
      title={title}
      body={change.startNew ? `이전 요청의 결과를 확인하지 못했습니다. 새 요청으로 진행합니다. ${body}` : body}
      confirmLabel={label}
      disabled={disabled}
      cancelDisabled={pending}
      onConfirm={onConfirm}
      onCancel={onCancel}
    />
  );
}
