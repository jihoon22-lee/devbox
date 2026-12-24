// One row that cannot be drawn must not take the conversation with it: it is stored, so it would fail every time.
import { Component, type ReactNode } from "react";
import type { ChatItemBody } from "../../../rpc/gen/rpc";
import s from "./Chat.module.css";

interface Props {
  body: ChatItemBody;
  children: ReactNode;
  /** Put under the stored text: the way to refuse an open request. */
  below?: ReactNode;
}

/** What is stored of the row, as characters. */
function stored(body: ChatItemBody): string {
  if ("text" in body && body.text) return body.text;
  return JSON.stringify(body, null, 2);
}

export class RowBoundary extends Component<Props, { body: ChatItemBody; failed: boolean }> {
  state = { body: this.props.body, failed: false };

  static getDerivedStateFromError() {
    return { failed: true };
  }

  /** A row that changed is a new object: it gets another try. */
  static getDerivedStateFromProps({ body }: Props, state: { body: ChatItemBody }) {
    return body === state.body ? null : { body, failed: false };
  }

  render() {
    const { body, children, below } = this.props;
    if (!this.state.failed) return children;
    return (
      <>
        <p className={s.note}>이 항목을 그리지 못했습니다</p>
        <pre className={s.code}>{stored(body)}</pre>
        {below}
      </>
    );
  }
}
