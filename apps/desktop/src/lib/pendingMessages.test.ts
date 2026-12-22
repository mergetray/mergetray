import { expect, it } from "vitest";
import type { SessionItemRecord } from "../bindings/SessionItemRecord";
import type { SessionTurn } from "../bindings/SessionTurn";
import {
  pendingMessages,
  promptText,
  turnOf,
  unconfirmed,
  type PendingMessage,
  type Transcript,
} from "./pendingMessages";

const turn = (turnId: string, status: SessionTurn["status"] = "in_progress"): SessionTurn => ({
  turnId,
  status,
  error: null,
  startedAt: 1,
  completedAt: status === "in_progress" ? null : 2,
});
const said = (itemId: string, turnId: string, text: string): SessionItemRecord => ({
  itemId,
  turnId,
  completedAt: 1,
  item: { type: "user_message", text },
});
const transcript = (change: Partial<Transcript>): Transcript => ({
  turns: [],
  items: [],
  active: true,
  currentTurnId: null,
  fetchedAt: 0,
  ...change,
});
const followUp = (change: Partial<PendingMessage> = {}): PendingMessage => ({
  id: "follow-up",
  text: "Next",
  sentAt: 5,
  acceptedAt: null,
  steers: null,
  known: new Set(["old"]),
  ...change,
});
const steer = (id: string, text: string): PendingMessage =>
  followUp({ id, text, steers: "turn", known: new Set(["prompt"]) });

it("writes attached files into the prompt as the core does", () => {
  expect(promptText("  Look  ", [])).toBe("Look");
  expect(promptText("Look", ["/a.png", "/b.txt"])).toBe(
    "Look\n\nFiles to inspect:\n- /a.png\n- /b.txt",
  );
  expect(promptText(" ", ["/a.png"])).toBe(
    "Please inspect the attached files.\n\nFiles to inspect:\n- /a.png",
  );
});

it("keeps a follow-up until its own turn has the message, even once accepted", () => {
  const message = followUp({ acceptedAt: 10 });
  const old = turn("old", "completed");
  // The refresh still shows the session before the send.
  expect(unconfirmed([message], transcript({ turns: [old], active: false, fetchedAt: 9 }))).toEqual(
    [message],
  );
  // Codex reports the turn before the message in it.
  expect(unconfirmed([message], transcript({ turns: [old, turn("new")] }))).toEqual([message]);
  expect(
    unconfirmed(
      [message],
      transcript({ turns: [old, turn("new")], items: [said("m", "new", "Next")] }),
    ),
  ).toEqual([]);
});

it("keeps a follow-up while its message is recorded but its turn isn't listed yet", () => {
  // Live items join the cached transcript before the refresh that adds their turn.
  const early = transcript({
    turns: [turn("old", "completed")],
    items: [said("m", "new", "Next")],
    active: false,
    fetchedAt: 11,
  });
  const sending = followUp();
  const accepted = followUp({ acceptedAt: 10 });
  expect(unconfirmed([sending], early)).toEqual([sending]);
  expect(unconfirmed([accepted], early)).toEqual([accepted]);
});

it("drops an accepted message that a later, settled transcript never recorded", () => {
  const settled = transcript({ turns: [turn("old", "completed")], active: false, fetchedAt: 11 });
  expect(unconfirmed([followUp({ acceptedAt: 10 })], settled)).toEqual([]);
  // Still on its way: only the send's own failure removes it.
  expect(unconfirmed([followUp()], settled)).toHaveLength(1);
});

it("confirms identical steers one record at a time", () => {
  const first = steer("a", "Faster");
  const second = steer("b", "Faster");
  const working = { turns: [turn("turn")], currentTurnId: "turn" };
  const prompt = said("prompt", "turn", "Faster");
  expect(unconfirmed([first, second], transcript({ ...working, items: [prompt] }))).toEqual([
    first,
    second,
  ]);
  expect(
    unconfirmed(
      [first, second],
      transcript({ ...working, items: [prompt, said("s1", "turn", "Faster")] }),
    ),
  ).toEqual([second]);
});

it("drops an accepted steer once its turn is over", () => {
  const message = { ...steer("a", "Faster"), acceptedAt: 10 };
  expect(
    unconfirmed(
      [message],
      transcript({ turns: [turn("turn", "completed")], active: false, fetchedAt: 11 }),
    ),
  ).toEqual([]);
});

it("doesn't take another sender's turn for a follow-up's own", () => {
  const message = followUp();
  const foreign = transcript({
    turns: [turn("old", "completed"), turn("theirs")],
    items: [said("m", "theirs", "Something else")],
    currentTurnId: "theirs",
  });
  expect(unconfirmed([message], foreign)).toEqual([message]);
  expect(turnOf(message, foreign)).toBeUndefined();
  // Its own turn, listed before the message in it.
  expect(
    turnOf(message, { ...foreign, turns: [...foreign.turns, turn("own")], currentTurnId: "own" }),
  ).toBe("own");
});

it("follows a steer to the turn the core gave it", () => {
  const message = steer("a", "Faster");
  const moved = transcript({
    turns: [turn("turn", "completed"), turn("next")],
    currentTurnId: "next",
  });
  expect(turnOf(message, moved)).toBe("next");
  expect(unconfirmed([message], { ...moved, items: [said("s", "next", "Faster")] })).toEqual([]);

  const id = pendingMessages.add("session", message);
  pendingMessages.accept("session", id, "next");
  expect(pendingMessages.of("session")[0]?.steers).toBe("next");
  pendingMessages.clear("session");
});
