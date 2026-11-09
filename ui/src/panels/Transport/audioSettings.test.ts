import { describe, expect, it } from "vitest";
import type { AudioDeviceDetail, AudioDevices } from "../../api/types";
import { BUFFERS, bufferMs, buffersFor, deviceFor, formFrom, hostLabel, ratesFor, requestFor } from "./audioSettings";

const usb: AudioDeviceDetail = {
  name: "USB Audio",
  default: false,
  sample_rates: [44100, 48000, 96000],
  default_sample_rate: 48000,
  buffer_range: [64, 1024],
};
const builtIn: AudioDeviceDetail = { name: "Built-in", default: true, sample_rates: [], default_sample_rate: null, buffer_range: null };

describe("audio settings", () => {
  it("fills the form from the current choice, defaults as empty", () => {
    const d: AudioDevices = {
      devices: ["Built-in"],
      device: null,
      buffer_size: 256,
      hosts: [],
      host: "jack",
      sample_rate: null,
      details: [builtIn],
    };
    expect(formFrom(d)).toEqual({ host: "jack", device: "", sample_rate: 0, buffer_size: 256, remember: true });
  });

  it("labels hosts", () => {
    expect(hostLabel({ id: "alsa", available: true, default: true })).toBe("ALSA (default)");
    expect(hostLabel({ id: "jack", available: false, default: false })).toBe("JACK / PipeWire-JACK (not running)");
  });

  it("offers what the device supports", () => {
    expect(deviceFor([builtIn, usb], "USB Audio")).toBe(usb);
    expect(deviceFor([builtIn, usb], "")).toBe(builtIn);
    expect(ratesFor(usb)).toEqual([44100, 48000, 96000]);
    expect(ratesFor(builtIn)).toEqual([44100, 48000, 96000]);
    expect(buffersFor(usb)).toEqual([64, 128, 256, 512, 1024]);
    expect(buffersFor(builtIn)).toEqual(BUFFERS);
    expect(buffersFor({ ...usb, buffer_range: [5000, 6000] })).toEqual(BUFFERS);
  });

  it("says what a buffer costs and sends the whole form", () => {
    expect(bufferMs(256, 48000)).toBe("5.3 ms");
    expect(bufferMs(0, 48000)).toBe("");
    expect(requestFor({ host: "", device: "USB Audio", sample_rate: 48000.4, buffer_size: -3, remember: false })).toEqual({
      host: "",
      device: "USB Audio",
      sample_rate: 48000,
      buffer_size: 0,
      remember: false,
    });
  });
});
