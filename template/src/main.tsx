import { StrictMode } from "react";
import { version } from "../package.json";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import { followLight } from "./ui/light";
import { Toasts } from "./ui/Toast";
import "./style.css";

followLight();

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
