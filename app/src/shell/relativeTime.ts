export function relativeTime(atMs: number, now: number) {
  const minutes = Math.floor(Math.max(0, now - atMs) / 60_000);
  return minutes === 0
    ? "방금"
    : minutes < 60
      ? `${minutes}분 전`
      : minutes < 1440
        ? `${Math.floor(minutes / 60)}시간 전`
        : `${Math.floor(minutes / 1440)}일 전`;
}
