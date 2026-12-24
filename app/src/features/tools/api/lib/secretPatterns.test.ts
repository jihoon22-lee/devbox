import cases from "../../../../../../crates/api/tests/fixtures/raw-storage-token-cases.json";
import { redactKnownTokenPatterns } from "./secretPatterns";

test.each(cases)("$label is masked as the daemon sees it", ({ text, sensitive }) => {
  expect(redactKnownTokenPatterns(text) !== text).toBe(sensitive);
});
