import { useEffect, useRef } from "react";
import { meters } from "../../api/client";
import { onFrame } from "../../components";
import { isClip, levelFrom } from "./helpers";

/** The master's clip light: latches on any sample over full scale until clicked (or peaks reset). */
export function Clip({ resetToken }: { resetToken: number }) {
  const el = useRef<HTMLButtonElement>(null);
  const hot = useRef(false);

  const show = (on: boolean) => {
    hot.current = on;
    el.current?.classList.toggle("is-hot", on);
  };

  useEffect(() => show(false), [resetToken]);

  useEffect(
    () =>
      onFrame(() => {
        if (!hot.current && isClip(levelFrom(meters.latest, meters.at, performance.now(), "master"))) show(true);
        return false;
      }),
    [],
  );

  return (
    <button
      ref={el}
      className="mx-clip"
      data-testid="master-clip"
      title="Master clip: lights when the output goes over 0 dBFS (click to clear)"
      onClick={(e) => {
        e.stopPropagation();
        show(false);
      }}
    >
      CLIP
    </button>
  );
}
