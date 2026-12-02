/// <reference types="vite/client" />
import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { StickyWindowApp } from "./components/StickyWindowApp";
import { I18nProvider } from "./i18n";
import "./index.css";

// Suppress default WebView2 browser context menu outside editable inputs/editors
// and block unintended browser shortcuts so the app behaves like a native desktop app.
function installNativeAppGuards() {
  window.addEventListener("contextmenu", (e) => {
    if (e.defaultPrevented) return;
    const target = e.target as HTMLElement | null;
    if (target) {
      const isEditable =
        target.tagName === "INPUT" ||
        target.tagName === "TEXTAREA" ||
        target.isContentEditable ||
        Boolean(target.closest('[contenteditable="true"], .ProseMirror'));
      if (isEditable) return;
    }
    const selection = window.getSelection()?.toString().trim();
    if (selection) return;
    e.preventDefault();
  });

  window.addEventListener("keydown", (e) => {
    const key = e.key.toLowerCase();
    // Block browser print & history navigation shortcuts
    if ((e.ctrlKey || e.metaKey) && key === "p") {
      e.preventDefault();
      return;
    }
    if (e.altKey && (e.key === "ArrowLeft" || e.key === "ArrowRight")) {
      e.preventDefault();
      return;
    }
    // Block page reload shortcuts in production builds
    if (!import.meta.env.DEV) {
      if (e.key === "F5" || ((e.ctrlKey || e.metaKey) && key === "r")) {
        e.preventDefault();
      }
    }
  });
}

installNativeAppGuards();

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
    <I18nProvider>
      <RootRouter />
    </I18nProvider>
  </React.StrictMode>
);
