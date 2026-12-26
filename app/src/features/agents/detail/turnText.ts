import { codeOf, HIDDEN } from "../chat/unseen";

export const commandsText = (count: number) =>
  `이 회차에 명령 ${count}개를 실행했습니다. 명령으로 바뀐 파일은 구분할 수 없습니다.`;
export const moreText = (count: number) => `파일 ${count}개가 더 있지만 저장하지 않았습니다.`;
export const missingText = (bytes: number) => `가운데 ${bytes}바이트가 빠졌습니다`;
export const diffText = (diff: string) => diff.replace(HIDDEN, (char) => codeOf(char.codePointAt(0)!));
