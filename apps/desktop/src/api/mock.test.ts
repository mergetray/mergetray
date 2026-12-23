// @vitest-environment happy-dom
import { expect, it } from "vitest";
import { promptText } from "../lib/pendingMessages";
import { mockBackend } from "./mock";

it("records a steer with its attached files, as the core does", async () => {
  const streams = await mockBackend.listStreams();
  const details = await Promise.all(
    streams.map(({ stream }) => mockBackend.streamDetail(stream.id)),
  );
  const session = details
    .flatMap((detail) => detail.sessions.map((summary) => summary.session))
    .find(({ state, provider }) => state === "working" && provider !== "antigravity");
  if (!session) throw new Error("Missing a working mock session");
  await mockBackend.dispatch({
    type: "steer_session",
    sessionId: session.id,
    text: " Look ",
    files: ["/a.png"],
  });
  const { items } = await mockBackend.sessionDetail(session.id);
  expect(items.flatMap(({ item }) => (item.type === "user_message" ? [item.text] : []))).toContain(
    promptText("Look", ["/a.png"]),
  );
});
