import "./emptystate.css";

/** A line where a list will be, while the studio is slow to answer: nothing for the first moment, so a quick answer does not flash it. */
export const Loading = ({ className = "" }: { className?: string }) => (
  <div className={`muted loading-line ${className}`} role="status">
    Loading…
  </div>
);
