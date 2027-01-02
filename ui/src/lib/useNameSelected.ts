import { useEffect, useRef } from "react";

/** The name a dialog opens with is selected once it is in the field, so typing another one takes its place. */
export function useNameSelected(open: boolean, value: string, offered: string) {
  const ref = useRef<HTMLInputElement>(null);
  const done = useRef(false);
  useEffect(() => {
    if (!open) done.current = false;
    else if (!done.current && value === offered) {
      done.current = true;
      ref.current?.select();
    }
  }, [open, value, offered]);
  return ref;
}
