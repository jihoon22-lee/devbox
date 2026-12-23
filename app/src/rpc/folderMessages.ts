import { type Messages, path } from "./messageDetail";

/** Messages for the read-only view of a task's or a shell's folder. */
export const FOLDER_MESSAGES: Messages<"folders"> = {
  "folders.source_not_found": { title: "작업이나 터미널을 찾을 수 없습니다." },
  "folders.gone": (detail) => ({ title: `폴더가 없어졌거나 다른 폴더로 바뀌었습니다: ${path(detail)}` }),
  "folders.private": { title: "Devbox가 쓰는 폴더는 열 수 없습니다." },
  "folders.not_found": { title: "폴더 보기가 닫혔습니다.", action: "다시 열어 주세요." },
  "folders.entry_not_found": { title: "파일이나 폴더를 찾을 수 없습니다." },
  "folders.state_changed": { title: "목록을 읽는 동안 폴더가 바뀌었습니다.", action: "목록을 다시 불러오세요." },
  "folders.limit_exceeded": { title: "항목이 너무 많아 목록을 열 수 없습니다." },
  "folders.invalid_input": { title: "경로를 확인해 주세요." },
};
