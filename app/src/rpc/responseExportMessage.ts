import { field, type Message } from "./messageDetail";

const reasons: Readonly<Record<string, Message>> = {
  pending: {
    title: "응답 기록을 아직 저장하고 있습니다.",
    action: "잠시 뒤 같은 작업을 다시 확인하세요. 요청을 다시 보내지는 않습니다.",
  },
  origin: {
    title: "응답을 보낸 프로젝트나 컬렉션이 바뀌었습니다.",
    action: "원래 프로젝트와 컬렉션이 그대로 있는지 확인해 주세요.",
  },
  provenance: {
    title: "응답의 출처를 확인할 수 없습니다.",
    action: "이전 세션이나 오래된 기록은 내보낼 수 없습니다. 이번 세션의 최근 응답을 선택해 주세요.",
  },
  history: {
    title: "저장된 응답 기록을 확인할 수 없습니다.",
    action: "기록 목록을 열어 응답이 남아 있고 변경되지 않았는지 확인해 주세요.",
  },
  incomplete: {
    title: "응답을 끝까지 받지 못했습니다.",
    action: "요청의 완료 상태를 확인하고 전송이 끝난 응답을 선택해 주세요.",
  },
  redaction: {
    title: "비밀 값 보호를 완료하지 못해 응답을 내보낼 수 없습니다.",
    action: "인증 헤더와 쿠키 설정을 확인해 주세요. 보호가 완료된 응답만 내보낼 수 있습니다.",
  },
  size: {
    title: "응답을 노트 형식으로 바꾸면 허용 크기를 넘습니다.",
    action: "주소와 본문이 더 짧은 응답을 선택해 주세요.",
  },
  encoding: {
    title: "응답을 텍스트로 읽을 수 없습니다.",
    action: "응답 본문이 UTF-8 형식이고 널 문자가 없는지 확인해 주세요.",
  },
};

/** The API export and note append paths use the same allow-listed failure reasons. */
export function responseExportMessage(detail: unknown): Message {
  const reason = field(detail, "reason");
  const known = typeof reason === "string" && Object.hasOwn(reasons, reason) ? reasons[reason] : undefined;
  if (known) return known;
  return {
    title: "이 응답 기록을 내보낼 수 없습니다.",
    action: "응답 기록과 요청의 완료 상태를 확인해 주세요. 요청을 자동으로 다시 보내지는 않습니다.",
  };
}
