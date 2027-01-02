import type { ExternalFault } from "./gen/rpc";
import { field } from "./messageDetail";

const text: Record<ExternalFault, string> = {
  invalid: "주소, 작업 식별자와 입력 형식을 확인하세요.",
  unsupported: "등록한 주소에서 지원하는 통신 방식과 버전을 확인하세요.",
  readOnly: "조회만 가능한 연결입니다. 서버 기능과 전송 허용 설정을 확인하세요.",
  changed: "대상, 질문 또는 권한이 바뀌었거나 이미 처리한 요청입니다. 기록을 확인하세요.",
  unavailable: "연결할 수 없습니다. 대상 주소와 네트워크 상태를 확인하세요.",
  auth: "인증이 필요하거나 접근이 거절됐습니다. 연결의 비밀 이름과 서버 권한을 확인하세요.",
  protocol: "응답 형식이나 순서가 맞지 않습니다. 기록에서 처리 여부를 확인하세요.",
  tooLarge: "입력, 응답 또는 보관 가능한 작업 수의 한도를 넘었습니다.",
  rejected: "외부 서버가 요청을 거절했습니다.",
  disconnected: "연결이 끊겼습니다. 기록을 먼저 확인하세요.",
  canceled: "수신을 중단했습니다. 원격 실행은 계속될 수 있습니다.",
  busy: "이 연결에서 처리 중인 작업이 있습니다. 기록을 확인한 뒤 다시 시도하세요.",
  notFound: "연결이나 작업을 찾을 수 없습니다.",
  secrets: "비밀 값이나 가림 상태를 확인할 수 없습니다. 비밀 저장소와 연결 설정을 확인하세요.",
  expired: "입력을 요청한 시각 또는 응답 기한을 확인하세요.",
};
export function connectionMessage(detail: unknown) {
  const reason = field(detail, "reason");
  return {
    title:
      typeof reason === "string" && Object.hasOwn(text, reason)
        ? text[reason as ExternalFault]
        : "외부 연결을 확인할 수 없습니다.",
  };
}
