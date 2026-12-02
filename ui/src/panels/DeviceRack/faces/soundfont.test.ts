import { describe, expect, it } from "vitest";
import { libraryDrop, libraryKind, libraryName } from "./soundfont";

/** A DataTransfer as a browser drop gives it: desktop files, or text. */
function drop(opts: { files?: File[]; text?: string; uri?: string }): DataTransfer {
  const data: Record<string, string> = { "text/plain": opts.text ?? "", "text/uri-list": opts.uri ?? "" };
  return {
    files: opts.files ?? [],
    types: [...(opts.files?.length ? ["Files"] : []), ...Object.keys(data).filter((k) => data[k])],
    getData: (t: string) => data[t] ?? "",
  } as unknown as DataTransfer;
}

describe("library drops on a multisampler face", () => {
  it("classifies .sf2 and .sfz by name, any case", () => {
    expect(libraryKind("SMSF_V3.sf2")).toBe("sf2");
    expect(libraryKind("Piano.SFZ")).toBe("sfz");
    expect(libraryKind("kick.wav")).toBeNull();
    expect(libraryKind("sf2")).toBeNull();
  });

  it("takes a desktop SoundFont file as the library, and ignores WAVs", () => {
    const sf2 = new File([new Uint8Array([1, 2, 3])], "SMSF_V3.sf2");
    const found = libraryDrop(drop({ files: [sf2] }));
    expect(found).toEqual({ kind: "file", file: sf2, files: [sf2] });
    expect(libraryName(found!)).toBe("SMSF_V3.sf2");
    expect(libraryDrop(drop({ files: [new File([], "kick.wav")] }))).toBeNull();
  });

  it("reads a library dragged from the file manager as a uri list, decoded to its path", () => {
    expect(libraryDrop(drop({ uri: "file:///home/me/My%20Banks/Test%20Piano.sf2" }))).toEqual({
      kind: "path",
      path: "/home/me/My Banks/Test Piano.sf2",
    });
  });

  it("carries every file of a multi-file drop, so an .sfz comes with its WAVs", () => {
    const sfz = new File(["<region> sample=kick.wav"], "kit.sfz");
    const wav = new File([new Uint8Array([0])], "kick.wav");
    const found = libraryDrop(drop({ files: [wav, sfz] }));
    expect(found).toEqual({ kind: "file", file: sfz, files: [wav, sfz] });
  });

  it("takes a path dropped as text (a file manager's uri list, or plain text)", () => {
    expect(libraryDrop(drop({ uri: "file:///home/me/Downloads/SMSF_V3.sf2\r\n" }))).toEqual({
      kind: "path",
      path: "/home/me/Downloads/SMSF_V3.sf2",
    });
    expect(libraryDrop(drop({ text: "/home/me/banks/piano.sfz" }))).toEqual({ kind: "path", path: "/home/me/banks/piano.sfz" });
    expect(libraryName({ kind: "path", path: "/home/me/banks/piano.sfz" })).toBe("piano.sfz");
    expect(libraryDrop(drop({ text: "/home/me/kick.wav" }))).toBeNull();
  });
});
