import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { StickyWindowApp } from "./components/StickyWindowApp";
import "./index.css";

function RootRouter() {
  const params = new URLSearchParams(window.location.search);
  const mode = params.get("mode");
  const vaultId = params.get("vaultId");
  const noteId = params.get("noteId");
  const collapsed = params.get("collapsed") === "1";

  if (mode === "sticky" && vaultId && noteId) {
    return (
      <StickyWindowApp
        vaultId={vaultId}
        noteId={noteId}
        initialCollapsed={collapsed}
      />
    );
  }
  return <App />;
}

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <RootRouter />
  </React.StrictMode>
);
