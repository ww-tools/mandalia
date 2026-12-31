import "../../vendor/petal/base.css";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./app/App.tsx";
import { Messages } from "./app/Messages.tsx";
import { dressFromMemory } from "./look.ts";

dressFromMemory();
const root = document.getElementById("root");
if (root !== null)
  createRoot(root).render(
    <StrictMode>
      <App />
      <Messages />
    </StrictMode>,
  );
