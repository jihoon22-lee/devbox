import { expect, it } from "vitest";
import { ownedBy, ownerOf, projectOf } from "./owner";

it("reads a record without a project as personal", () => {
  expect(ownerOf({ projectId: null })).toEqual({ kind: "personal" });
  expect(ownerOf({ projectId: "p" })).toEqual({ kind: "project", id: "p" });
});

it("names a project only for a project's owner", () => {
  expect(projectOf({ kind: "project", id: "p" })).toBe("p");
  expect(projectOf({ kind: "personal" })).toBeUndefined();
});

it("names the owner of a request, a project as before", () => {
  expect(ownedBy({ kind: "project", id: "p" })).toEqual({ projectId: "p" });
  expect(ownedBy({ kind: "personal" })).toEqual({ owner: { kind: "personal" } });
});
