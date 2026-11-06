import { expect, it } from "vitest";
import type { InboxRequest } from "../../api/types";
import { ordered } from "./order";

const req = (id: number, handledAt?: number): InboxRequest => ({
  id,
  text: `r${id}`,
  by: "human",
  at_ms: id,
  handled: handledAt === undefined ? undefined : { reply: "ok", by: "claude", at_ms: handledAt },
});

it("puts open requests first, oldest first, then handled ones newest first", () => {
  const list = [req(1, 10), req(2), req(3, 30), req(4)];
  expect(ordered(list).map((r) => r.id)).toEqual([2, 4, 3, 1]);
});
