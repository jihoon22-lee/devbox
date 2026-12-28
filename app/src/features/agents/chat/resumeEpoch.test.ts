import { act, cleanup } from "@testing-library/react";
import { mountFeed, nextFrame, openRow, timelinePage } from "./testing";

afterEach(cleanup);

test.each([true, false])(
  "a buffered live piece from before replay cannot claim the replay's next part, tagged %s",
  async (tagged) => {
    const chat = await mountFeed();
    const held = { ...openRow(1, "base", 1), continuation: "old-series" };
    await chat.reply(timelinePage([held], 7));
    await chat.reconnect();
    await chat.asked(2);

    // The old actor publishes its uncommitted part while the page is in flight.
    // Before answering the daemon starts replay at the same durable part.
    await act(async () =>
      chat.notice(7, [{ position: 1, part: 2, text: "-old", continuation: tagged ? held.continuation : undefined }]),
    );
    const replay = { ...held, continuation: "new-series" };
    await chat.reply(timelinePage([replay], 7));
    const during = chat.texts();

    // Only this piece belongs to the new series. A reader may instead request
    // the authoritative row when it cannot identify the buffered piece.
    await act(async () => chat.notice(7, [{ position: 1, part: 2, text: "-new", continuation: replay.continuation }]));
    await nextFrame();
    if (chat.reads().length > 2) {
      await chat.reply(timelinePage([{ ...openRow(1, "base-new", 2), continuation: replay.continuation }], 8));
    }
    expect({ during, after: chat.texts() }).toEqual({ during: ["base"], after: ["base-new"] });
  },
);
