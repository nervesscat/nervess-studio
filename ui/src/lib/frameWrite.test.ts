import { describe, expect, it } from "vitest";
import { glideX, writeText, writeX } from "./frameWrite";

/** Just enough of an element: counts style and text writes, records animations. */
function fakeEl() {
  const writes = { transform: 0, visibility: 0, text: 0 };
  const style = {
    _t: "",
    _v: "",
    get transform() {
      return this._t;
    },
    set transform(v: string) {
      writes.transform++;
      this._t = v;
    },
    get visibility() {
      return this._v;
    },
    set visibility(v: string) {
      writes.visibility++;
      this._v = v;
    },
  };
  const anims: { keyframes: Keyframe[]; cancelled: boolean; currentTime: number }[] = [];
  const text = { nodeType: 3, nextSibling: null, data: "" };
  const el = {
    style,
    firstChild: text,
    set textContent(_: string) {
      throw new Error("the text node should be kept");
    },
    animate(keyframes: Keyframe[]) {
      const a = { keyframes, cancelled: false, currentTime: 0, cancel: () => (a.cancelled = true) };
      anims.push(a);
      return a as unknown as Animation;
    },
  };
  const setData = Object.getOwnPropertyDescriptor(text, "data");
  Object.defineProperty(text, "data", {
    get: () => setData?.value,
    set: (v: string) => {
      writes.text++;
      if (setData) setData.value = v;
    },
  });
  return { el: el as unknown as HTMLElement, writes, anims, text };
}

describe("writeText", () => {
  it("changes the text node in place, only when the text changes", () => {
    const { el, writes, text } = fakeEl();
    writeText(el, "1:1:000");
    writeText(el, "1:1:000");
    writeText(el, "1:2:000");
    expect(writes.text).toBe(2);
    expect(text.data).toBe("1:2:000");
  });
});

describe("writeX", () => {
  it("writes a moved pixel once and hides outside the box", () => {
    const { el, writes } = fakeEl();
    writeX(el, 10.2, 100);
    writeX(el, 9.8, 100);
    expect(writes.transform).toBe(1);
    expect(el.style.transform).toBe("translateX(10px)");
    writeX(el, 150, 100);
    expect(el.style.visibility).toBe("hidden");
    writeX(el, 151, 100);
    expect(writes.visibility).toBe(2);
  });
});

describe("glideX", () => {
  it("animates once while on course and restarts on a jump", () => {
    const { el, anims } = fakeEl();
    const v = 0.1; // px per ms
    glideX(el, 10, v, 1000);
    expect(anims).toHaveLength(1);
    anims[0].currentTime = 100;
    glideX(el, 20.5, v, 1000); // where the animation already is
    expect(anims).toHaveLength(1);
    anims[0].currentTime = 200;
    glideX(el, 2, v, 1000); // a loop wrap
    expect(anims).toHaveLength(2);
    expect(anims[0].cancelled).toBe(true);
    expect(anims[1].keyframes[0]).toEqual({ transform: "translateX(2px)" });
  });

  it("pins the element when stopped", () => {
    const { el, anims } = fakeEl();
    glideX(el, 10, 0.1, 1000);
    glideX(el, 40, 0, 1000);
    expect(anims[0].cancelled).toBe(true);
    expect(el.style.transform).toBe("translateX(40px)");
  });
});
