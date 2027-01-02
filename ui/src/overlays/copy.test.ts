import { expect, it, vi } from "vitest";
import { copyText } from "./copy";

const toast = vi.hoisted(() => vi.fn());
vi.mock("./toasts", () => ({ toast }));

it("says that it copied, and shows the text when it could not", async () => {
  const writeText = vi.fn().mockResolvedValueOnce(undefined).mockRejectedValueOnce(new Error("denied"));
  vi.stubGlobal("navigator", { clipboard: { writeText } });
  copyText("/a.wav", "Path");
  await vi.waitFor(() => expect(toast).toHaveBeenLastCalledWith("Path copied", "success"));
  copyText("/a.wav", "Path");
  await vi.waitFor(() => expect(toast).toHaveBeenLastCalledWith("Could not copy: /a.wav", "error"));
  vi.unstubAllGlobals();
});
