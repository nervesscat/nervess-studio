import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import { installDevErrorCapture } from "./api/devErrors";
import { DevErrorBoundary } from "./components/DevErrorBoundary";
import "./theme.css";

installDevErrorCapture();

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <DevErrorBoundary>
      <App />
    </DevErrorBoundary>
  </StrictMode>,
);
