import { StrictMode } from "react";
import { version } from "../package.json";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import { applyLook, followLight, Toasts } from "../vendor/petal/ui";
import "../vendor/petal/base.css";
import "./app.css";

followLight();
applyLook();

const root = document.getElementById("root");
if (root) {
  createRoot(root).render(
    <StrictMode>
      <App />
      {/* mandalia writes the number into package.json when a version is finished. */}
      {version !== "0.0.0" && <footer className="version soft small figures">Version {version}</footer>}
      <Toasts />
    </StrictMode>,
  );
}
