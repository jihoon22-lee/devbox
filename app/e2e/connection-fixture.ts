import { once } from "node:events";
import { createServer, type IncomingMessage, type ServerResponse } from "node:http";
import { test as base } from "./support";

const job = { id: "job-1", contextId: "job-group", status: { state: "TASK_STATE_WORKING" } };
type Packet = Record<string, unknown>;

function json(response: ServerResponse, value: unknown) {
  response.writeHead(200, { "content-type": "application/json" });
  response.end(JSON.stringify(value));
}

export class ConnectionPeer {
  readonly requests: string[] = [];
  readonly posts: Packet[] = [];
  hold = false;
  stream: "idle" | "open" | "closed" = "idle";
  endpoint = "";

  receive(request: IncomingMessage, response: ServerResponse) {
    const path = request.url?.split("?")[0];
    const route = request.method + " " + path;
    this.requests.push(route);
    if (request.headers.authorization || request.headers.cookie) {
      response.writeHead(403).end();
      return;
    }
    if (route === "OPTIONS /work") {
      response.writeHead(204).end();
      return;
    }
    if (route === "GET /.well-known/agent-card.json") {
      return json(response, {
        name: "Owned peer",
        description: "Synthetic reports",
        version: "1",
        capabilities: {},
        supportedInterfaces: [{ url: this.endpoint, protocolBinding: "HTTP+JSON", protocolVersion: "1.0" }],
        defaultInputModes: ["text/plain"],
        defaultOutputModes: ["text/plain"],
        skills: [{ id: "reports", name: "Reports", description: "Synthetic only", tags: ["text"] }],
      });
    }
    if (route === "GET /work/tasks") {
      return json(response, { pageSize: 1, totalSize: 1, nextPageToken: "", tasks: [job] });
    }
    if (route === "GET /work/tasks/job-1") {
      return json(response, {
        ...job,
        artifacts: [{ artifactId: "report", parts: [{ text: "모의 조회 산출물" }] }],
      });
    }
    if (route !== "POST /work/message:send" && route !== "POST /work") {
      response.writeHead(404).end();
      return;
    }
    let data = "";
    request.setEncoding("utf8");
    request.on("error", () => response.destroy());
    request.on("data", (chunk: string) => {
      data += chunk;
      if (data.length > 64 * 1024) request.destroy();
    });
    request.on("end", () => {
      let packet: Packet;
      try {
        packet = JSON.parse(data);
        if (!packet || typeof packet !== "object" || Array.isArray(packet)) throw new Error();
      } catch {
        response.writeHead(400).end();
        return;
      }
      this.posts.push(packet);
      if (route === "POST /work/message:send") {
        // Lose only the response, after the full request has reached the peer.
        response.destroy();
        return;
      }
      this.events(response, packet);
    });
  }

  private events(response: ServerResponse, packet: Packet) {
    const { threadId, runId, resume } = packet;
    const events: Packet[] = [
      { type: "RUN_STARTED", protocolVersion: "1.0", threadId, runId },
      { type: "TEXT_MESSAGE_START", messageId: "report", role: "assistant" },
      {
        type: "TEXT_MESSAGE_CONTENT",
        messageId: "report",
        delta: resume ? "표로 정리했습니다." : "입력을 기다립니다.",
      },
      { type: "TEXT_MESSAGE_END", messageId: "report" },
    ];
    if (!this.hold) {
      const outcome = resume
        ? { type: "success" }
        : {
            type: "interrupt",
            interrupts: [
              { id: "format", reason: "question", message: "어떤 형식으로 정리할까요?" },
              { id: "caption", reason: "question", message: "표 제목을 정하세요." },
            ],
          };
      events.push({ type: "RUN_FINISHED", threadId, runId, outcome });
    }
    const data = events.map((event) => "data: " + JSON.stringify(event) + "\n\n").join("");
    response.writeHead(200, { "content-type": "text/event-stream" });
    if (!this.hold) {
      response.end(data);
      return;
    }
    this.stream = "open";
    response.once("close", () => {
      this.stream = "closed";
    });
    response.write(data);
  }
}

export const test = base.extend<{ peer: ConnectionPeer }>({
  peer: async ({}, use) => {
    const peer = new ConnectionPeer();
    const server = createServer((request, response) => peer.receive(request, response));
    try {
      server.listen(0, "127.0.0.1");
      await once(server, "listening");
      const address = server.address();
      if (!address || typeof address === "string") throw new Error("No local test address");
      peer.endpoint = "http://127.0.0.1:" + address.port + "/work";
      await use(peer);
    } finally {
      if (server.listening) {
        const closed = once(server, "close");
        server.close();
        // Also release an unfinished event stream on failure or test timeout.
        server.closeAllConnections();
        await closed;
      }
    }
  },
});
