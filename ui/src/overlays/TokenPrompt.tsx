import { useEffect, useRef, useState } from "react";
import { onTokenNeeded, tokenNeeded, tokenUrl } from "../api/auth";
import { useDialogKeys } from "../components/DialogClose";
import "./overlays.css";

/**
 * Shown when the studio answers 401: it was started with an auth token (to be reachable from
 * other machines) and this browser has not given it. Opening the page with `?token=` lets the
 * studio set its cookie and come back here without the token in the address bar.
 */
export function TokenPrompt() {
  const [open, setOpen] = useState(tokenNeeded());
  const [token, setToken] = useState("");
  const ref = useRef<HTMLInputElement>(null);
  useDialogKeys(ref, open);

  useEffect(() => onTokenNeeded(setOpen), []);
  useEffect(() => {
    if (open) requestAnimationFrame(() => ref.current?.focus());
  }, [open]);

  if (!open) return null;
  const submit = () => {
    if (token.trim()) location.assign(tokenUrl(token, location.href));
  };

  return (
    <div className="overlay ask-overlay">
      <form
        className="ask-sheet"
        role="dialog"
        aria-label="Studio token"
        onSubmit={(e) => {
          e.preventDefault();
          submit();
        }}
      >
        <div className="ask-head">
          <span className="ask-title">This studio needs its token</span>
          <span className="muted">It was started with --token or auth_token</span>
        </div>
        <input
          ref={ref}
          className="ask-input"
          type="password"
          autoComplete="current-password"
          placeholder="Auth token"
          value={token}
          onChange={(e) => setToken(e.target.value)}
        />
        <div className="ask-foot">
          <span className="muted">Kept in a cookie for this studio</span>
          <button className="on" type="submit" disabled={!token.trim()}>
            Connect
          </button>
        </div>
      </form>
    </div>
  );
}
