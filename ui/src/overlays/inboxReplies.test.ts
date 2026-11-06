import { describe, expect, it } from "vitest";
import type { InboxRequest } from "../api/types";
import { newlyHandled, replyText } from "./inboxReplies";

const req = (id: number, reply?: string): InboxRequest => ({
  id,
  text: `r${id}`,
  by: "human",
  at_ms: 0,
  handled: reply === undefined ? undefined : { reply, by: "claude", at_ms: 1 },
});

describe("inbox replies", () => {
  it("announces requests that were open and are now handled", () => {
    expect(newlyHandled(null, [req(1, "done")])).toEqual([]);
    expect(newlyHandled([req(1), req(2, "old")], [req(1, "added a pad"), req(2, "old")]).map((r) => r.id)).toEqual([1]);
    expect(newlyHandled([req(1)], [req(1), req(3, "quick")]).map((r) => r.id)).toEqual([3]);
  });
  it("reads as one short line", () => {
    expect(replyText(req(1, "  added\na pad "))).toBe("claude: added a pad");
    expect(replyText(req(1, ""))).toBe("claude: done");
    expect(replyText(req(1, "x".repeat(300)))).toHaveLength(200);
  });
});
