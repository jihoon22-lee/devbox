import { render, screen } from "@testing-library/react";
import { chatReady } from "../test-fixtures";
import { ToolFacts } from "./ToolFacts";

const NEVER = "이 버전으로 대화한 적이 없습니다";

test("what the tool cannot do or was not seen to do is named, and a version never talked with is said", () => {
  render(
    <ToolFacts
      support={chatReady({
        support: [
          ["approval", "yes"],
          ["steer", "no"],
          ["delegation", "unknown"],
        ],
        worked: "0.179.0",
      })}
    />,
  );
  expect(screen.getByText("안 되는 것: 실행 중 지시")).toBeInTheDocument();
  expect(screen.getByText("확인 필요: 위임")).toBeInTheDocument();
  expect(screen.getByText(NEVER)).toBeInTheDocument();
});

test("all yes leaves the version alone, and a missing model list is to be checked", () => {
  const view = render(<ToolFacts support={chatReady({ support: [["approval", "yes"]] })} />);
  expect(screen.queryByText(/안 되는 것|확인 필요/)).not.toBeInTheDocument();
  expect(screen.getByText("이 PC에서 대화를 확인한 버전: 0.180.0")).toBeInTheDocument();
  view.rerender(<ToolFacts support={chatReady({ models: null, version: null, worked: null })} />);
  expect(screen.getByText("확인 필요: 모델 목록")).toBeInTheDocument();
  expect(screen.getByText(NEVER)).toBeInTheDocument();
});

test("a tool the user registered is named, with what it said it can do", () => {
  const view = render(
    <ToolFacts
      registered
      support={chatReady({
        name: "Goose ACP",
        version: "1.2.0",
        support: [
          ["resume", "yes"],
          ["steer", "no"],
        ],
      })}
    />,
  );
  expect(screen.getByText("도구가 밝힌 이름과 버전: Goose ACP 1.2.0")).toBeInTheDocument();
  expect(screen.getByText("도구가 밝힌 기능: 재개")).toBeInTheDocument();
  expect(screen.getByText("안 되는 것: 실행 중 지시")).toBeInTheDocument();
  const told = (over: Parameters<typeof chatReady>[0], registered = true) =>
    view.rerender(<ToolFacts registered={registered} support={chatReady(over)} />);
  told({ name: "Goose", version: null, support: [["resume", "no"]] });
  expect(screen.getByText("도구가 밝힌 이름과 버전: Goose")).toBeInTheDocument();
  expect(screen.queryByText(/도구가 밝힌 기능/)).not.toBeInTheDocument();
  // It does not have to tell its name.
  told({ version: "1.2.0", support: [["resume", "yes"]] });
  expect(screen.getByText("도구가 밝힌 버전: 1.2.0")).toBeInTheDocument();
  expect(screen.getByText("도구가 밝힌 기능: 재개")).toBeInTheDocument();
  told({ version: null, support: [["resume", "yes"]] });
  expect(screen.getByText("도구가 밝힌 기능: 재개")).toBeInTheDocument();
  expect(screen.queryByText(/이름|도구가 밝힌 버전/)).not.toBeInTheDocument();
  // What a known tool can do goes without saying.
  told({ support: [["resume", "yes"]] }, false);
  expect(screen.queryByText(/도구가 밝힌/)).not.toBeInTheDocument();
});
