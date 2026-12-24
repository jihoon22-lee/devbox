import { relativeTime } from "./relativeTime";

test("relative times are precise at boundaries", () => {
  expect(relativeTime(2, 1)).toBe("방금");
  expect(relativeTime(0, 120_000)).toBe("2분 전");
  expect(relativeTime(0, 3600_000)).toBe("1시간 전");
  expect(relativeTime(0, 86400_000)).toBe("1일 전");
});
