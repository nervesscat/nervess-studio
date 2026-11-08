import { describe, expect, it, vi } from "vitest";
import { installFileDrop, type DropTarget } from "./fileDrop";

function fileEvent(type: string, names: string[], opts: { handled?: boolean } = {}) {
  const e = new Event(type, { cancelable: true });
  const files = names.map((n) => new File(["x"], n));
  Object.defineProperty(e, "dataTransfer", { value: { types: ["Files"], files, dropEffect: "none" } });
  if (opts.handled) e.preventDefault();
  return e;
}

const where: DropTarget = { midiAt: 4, audioAt: 5, track: null };

function setup() {
  const target = new EventTarget();
  const importFiles = vi.fn(async () => {});
  const setError = vi.fn();
  const uninstall = installFileDrop(target, { importFiles, where: () => where, setError });
  return { target, importFiles, setError, uninstall };
}

describe("file drops outside the playlist", () => {
  it("accept file drags so the webview does not open the file", () => {
    const { target } = setup();
    const over = fileEvent("dragover", []);
    target.dispatchEvent(over);
    expect(over.defaultPrevented).toBe(true);
  });

  it("import the files at the playhead", () => {
    const { target, importFiles } = setup();
    const drop = fileEvent("drop", ["kick.wav", "song.mid"]);
    target.dispatchEvent(drop);
    expect(drop.defaultPrevented).toBe(true);
    expect(importFiles).toHaveBeenCalledTimes(1);
    const [files, at] = importFiles.mock.calls[0] as unknown as [File[], DropTarget];
    expect(files.map((f) => f.name)).toEqual(["kick.wav", "song.mid"]);
    expect(at).toBe(where);
  });

  it("leave drops a panel already took alone", () => {
    const { target, importFiles } = setup();
    target.dispatchEvent(fileEvent("drop", ["kick.wav"], { handled: true }));
    expect(importFiles).not.toHaveBeenCalled();
  });

  it("say how to open a dropped project instead of importing it", () => {
    const { target, importFiles, setError } = setup();
    target.dispatchEvent(fileEvent("drop", ["Song.nervess"]));
    expect(setError).toHaveBeenCalledWith(expect.stringContaining("File › Open"));
    expect(importFiles).not.toHaveBeenCalled();
  });

  it("stop after the uninstall", () => {
    const { target, importFiles, uninstall } = setup();
    uninstall();
    target.dispatchEvent(fileEvent("drop", ["kick.wav"]));
    expect(importFiles).not.toHaveBeenCalled();
  });
});
