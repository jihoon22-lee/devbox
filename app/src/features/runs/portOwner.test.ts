import { portOwner } from "./portOwner";

const run = "0123456789abcdef";
const box = "fedcba9876543210";

test("the row names its own owner: a run before a container before the publisher", () => {
  expect(portOwner({ runId: run, containerId: box, publishedBy: box, label: "web" })).toEqual({
    kind: "run",
    id: run,
    label: "web",
  });
  expect(portOwner({ runId: null, containerId: box, publishedBy: run, label: "app-web-1" })).toEqual({
    kind: "container",
    id: box,
    label: "app-web-1",
  });
  expect(portOwner({ runId: null, containerId: null, publishedBy: box })).toEqual({
    kind: "container",
    id: box,
    label: "fedcba98",
  });
});

test("a row the daemon joined to nothing has no owner, whatever project it is in", () => {
  expect(portOwner({ runId: null, containerId: null })).toBeUndefined();
  expect(portOwner({ label: "web" })).toBeUndefined();
});
