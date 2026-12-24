import { expect, it } from "vitest";
import { ownerOf, projectOf } from "./owner";

it("reads a record without a project as personal", () => {
  expect(ownerOf({ projectId: null })).toEqual({ kind: "personal" });
  expect(ownerOf({ projectId: "p" })).toEqual({ kind: "project", id: "p" });
});

it("names a project only for a project's owner", () => {
  expect(projectOf({ kind: "project", id: "p" })).toBe("p");
  expect(projectOf({ kind: "personal" })).toBeUndefined();
});
