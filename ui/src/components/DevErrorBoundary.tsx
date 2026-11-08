import { Component, type ErrorInfo, type ReactNode } from "react";
import { reportDevError } from "../api/devErrors";

interface Props {
  children: ReactNode;
}

interface State {
  failed: boolean;
}

/**
 * Catches a render error below it: reports it to the dev error log and shows a plain notice in
 * place of the broken part, rather than a blank page. Reloading the page recovers.
 */
export class DevErrorBoundary extends Component<Props, State> {
  state: State = { failed: false };

  static getDerivedStateFromError(): State {
    return { failed: true };
  }

  componentDidCatch(error: Error, info: ErrorInfo): void {
    reportDevError({
      message: error.message || "render error",
      stack: error.stack,
      context: { componentStack: info.componentStack?.slice(0, 2000) },
    });
  }

  render(): ReactNode {
    if (!this.state.failed) return this.props.children;
    return (
      <div role="alert" style={{ padding: 24, fontFamily: "inherit" }}>
        The studio hit an error. Reload the page to carry on.
      </div>
    );
  }
}
