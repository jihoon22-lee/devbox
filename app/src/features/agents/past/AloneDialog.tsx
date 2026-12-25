import { Button, Dialog } from "../../../ui";
import { composing } from "../../../workbench/input";
import { ignoreHeld } from "../chat/useHeadSaid";

function loss(tool: string) {
  switch (tool) {
    case "codex":
      return "다른 곳에서 열려 있거나 닫은 지 1분이 안 되었으면 여기서는 열리지 않습니다.";
    case "opencode":
      return "두 곳에서 함께 쓰면 여기서 주고받은 내용이 다른 화면에는 보이지 않습니다.";
    default:
      return "두 곳에서 함께 쓰면 한쪽에서 주고받은 내용이 말없이 없어집니다.";
  }
}
export function AloneDialog({
  tool,
  reading,
  onAnswer,
}: {
  tool: string;
  reading?: boolean;
  onAnswer(yes: boolean): void;
}) {
  const answer = (yes: boolean) => {
    if (!composing()) onAnswer(yes);
  };
  return (
    <Dialog
      open
      onOpenChange={() => answer(false)}
      title={reading ? "이 대화가 다른 곳에서 돌고 있지 않습니까?" : "다른 곳에서 이 대화를 닫았습니까?"}
      footer={
        <>
          <Button onClick={() => answer(false)}>취소</Button>
          <Button variant="primary" onKeyDown={ignoreHeld} onClick={(event) => event.detail < 2 && answer(true)}>
            {reading ? "돌고 있지 않습니다. 가져오기" : "닫았습니다. 이어서 하기"}
          </Button>
        </>
      }
    >
      <p>
        {reading
          ? "Antigravity 대화는 읽기만 해도, 다른 곳에서 도는 답변이 멈춘 것으로 적힙니다."
          : `Devbox는 자기가 연 것만 압니다. ${loss(tool)}`}
      </p>
    </Dialog>
  );
}
