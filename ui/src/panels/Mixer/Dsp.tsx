import { useEffect, useRef } from "react";
import { meters } from "../../api/client";
import type { Id } from "../../api/types";
import { onFrame } from "../../components";
import { dspBand, dspShare, dspText } from "./helpers";

/** The track's share of the audio deadline while it plays ("12%"), red when it is a big part of
 * it: which track to freeze when the DSP meter runs hot. Updated per frame without re-rendering. */
export function Dsp({ track }: { track: Id }) {
  const el = useRef<HTMLSpanElement>(null);

  useEffect(() => {
    let shown = "";
    return onFrame(() => {
      const share = dspShare(meters.latest, meters.at, performance.now(), track);
      const text = dspText(share);
      if (text !== shown && el.current) {
        shown = text;
        el.current.textContent = text;
        el.current.dataset.band = dspBand(share);
      }
      return shown === "" ? false : undefined;
    }, el.current);
  }, [track]);

  return <span ref={el} className="mx-dsp" title="This track's share of the audio deadline (DSP load) while it plays" />;
}
