import { describe, expect, it } from "vitest";
import { dawProjectSummary, fileSafe, midiSummary, isAudioFile, isDawProjectFile, isMidiFile, isOtherProjectFile } from "./files";

describe("files", () => {
  it("recognises MIDI files", () => {
    expect(isMidiFile({ name: "Song.MID", type: "" } as File)).toBe(true);
    expect(isMidiFile({ name: "x", type: "audio/midi" } as File)).toBe(true);
    expect(isMidiFile({ name: "drums.wav", type: "audio/wav" } as File)).toBe(false);
    expect(isAudioFile({ name: "drums.WAV", type: "" } as File)).toBe(true);
    expect(isAudioFile({ name: "x", type: "audio/x-wav" } as File)).toBe(true);
    expect(isAudioFile({ name: "song.mp3", type: "audio/mpeg" } as File)).toBe(false);
  });
  it("recognises DAWproject files and sums up an import", () => {
    expect(isDawProjectFile({ name: "Song.DAWproject", type: "" } as File)).toBe(true);
    expect(isDawProjectFile({ name: "song.zip", type: "application/zip" } as File)).toBe(false);
    expect(isOtherProjectFile({ name: "Beat 3.FLP", type: "" } as File)).toBe(true);
    expect(isOtherProjectFile({ name: "Set.als", type: "" } as File)).toBe(true);
    expect(isOtherProjectFile({ name: "beat.dawproject", type: "" } as File)).toBe(false);
    expect(isOtherProjectFile({ name: "Score.musicxml", type: "" } as File)).toBe(true);
    expect(isOtherProjectFile({ name: "score.MXL", type: "" } as File)).toBe(true);
    expect(isOtherProjectFile({ name: "layout.xml", type: "" } as File)).toBe(false);
    const r = { tracks: 1, clips: 3, notes: 9, plugins: [], warnings: ["2 automation lane(s) are not imported"], application: "Bitwig Studio 5.0" };
    expect(dawProjectSummary("song.dawproject", r)).toBe(
      "song.dawproject from Bitwig Studio 5.0: 1 track, 3 clips. Not brought over: 2 automation lane(s) are not imported",
    );
    expect(dawProjectSummary("a.dawproject", { ...r, warnings: [], application: null, tracks: 2, clips: 1 })).toBe("a.dawproject: 2 tracks, 1 clip.");
  });
  it("sums up a MIDI import, with its tempo when the song has another", () => {
    const r = { tracks: 3, notes: 1, tempo_bpm: null, file_tempo_bpm: 92.0001 };
    const song = (tempo_bpm: number, tracks: number) => ({ tempo_bpm, tracks: Array(tracks).fill({}) });
    expect(midiSummary("a.mid", r, song(100, 2))).toBe("a.mid: 3 tracks, 1 note. Written at 92 BPM, it plays at the song's 100.");
    expect(midiSummary("a.mid", r, song(92, 2))).toBe("a.mid: 3 tracks, 1 note.");
    expect(midiSummary("a.mid", r, song(120, 0))).toBe("a.mid: 3 tracks, 1 note.");
  });
  it("makes file names safe", () => {
    expect(fileSafe('My: "song"?')).toBe("My song");
    expect(fileSafe("///")).toBe("Untitled");
  });
});
