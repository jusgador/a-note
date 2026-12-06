// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from "vitest";

const { ask, invoke } = vi.hoisted(() => ({ ask: vi.fn(), invoke: vi.fn() }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ ask }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

import { externalLinkTarget, linkClickHandler, openExternalLink } from "./links";

const t = (pt: string) => pt;
const flush = () => new Promise((resolve) => setTimeout(resolve, 0));

beforeEach(() => {
  ask.mockReset();
  invoke.mockReset();
});

describe("externalLinkTarget", () => {
  it.each([
    ["https://example.com/a?b=1", "https://example.com/a?b=1"],
    ["  HTTP://Example.com  ", "http://example.com/"],
    ["mailto:alguem@example.com", "mailto:alguem@example.com"],
  ])("lets %s out", (href, expected) => {
    expect(externalLinkTarget(href)).toBe(expected);
  });

  it.each([
    "javascript:alert(1)",
    "data:text/html,<script>alert(1)</script>",
    "file:///C:/Windows/System32/calc.exe",
    "tauri://localhost/index.html",
    "ms-msdt:/id PCWDiagnostic",
    "/index.html?mode=sticky&vaultId=x&noteId=y",
    "//evil.example/share",
    "index.html",
    "https://",
    "",
    null,
    undefined,
  ])("refuses %s", (href) => {
    expect(externalLinkTarget(href)).toBeNull();
  });
});

describe("openExternalLink", () => {
  it("shows the real address and opens it only after the user agrees", async () => {
    ask.mockResolvedValue(true);
    await openExternalLink("https://evil.example/login", t);
    expect(ask.mock.calls[0][0]).toContain("https://evil.example/login");
    expect(invoke).toHaveBeenCalledWith("plugin:opener|open_url", { url: "https://evil.example/login" });
  });

  it("names the buttons in the app's language (Android shows No/Yes otherwise)", async () => {
    ask.mockResolvedValue(false);
    await openExternalLink("https://example.com/", t);
    expect(ask.mock.calls[0][1]).toMatchObject({ okLabel: "Abrir", cancelLabel: "Cancelar" });
  });

  it("opens nothing when the user declines", async () => {
    ask.mockResolvedValue(false);
    await openExternalLink("https://evil.example/login", t);
    expect(invoke).not.toHaveBeenCalled();
  });

  it("does not even ask for addresses that may not leave the app", async () => {
    await openExternalLink("/index.html?mode=sticky&vaultId=x&noteId=y", t);
    await openExternalLink("javascript:alert(1)", t);
    expect(ask).not.toHaveBeenCalled();
    expect(invoke).not.toHaveBeenCalled();
  });
});

describe("linkClickHandler", () => {
  const click = (html: string, selector: string) => {
    const root = document.createElement("div");
    root.innerHTML = html;
    const event = new MouseEvent("click", { bubbles: true, cancelable: true });
    Object.defineProperty(event, "target", { value: root.querySelector(selector) });
    return { handled: linkClickHandler(t)(null, event), event };
  };

  it("never lets a link navigate the app window, whatever its target", async () => {
    ask.mockResolvedValue(false);
    for (const target of ["_self", "_top", "_blank"]) {
      const { handled, event } = click(
        `<p><a href="https://evil.example/" target="${target}"><strong>clique</strong></a></p>`,
        "strong"
      );
      expect(handled).toBe(true);
      expect(event.defaultPrevented).toBe(true);
    }
    await flush();
    expect(ask).toHaveBeenCalledTimes(3);
    expect(invoke).not.toHaveBeenCalled();
  });

  it("blocks links to the app's own pages without asking anything", async () => {
    const { handled, event } = click(`<a href="/index.html?mode=sticky&vaultId=x&noteId=y">x</a>`, "a");
    await flush();
    expect(handled).toBe(true);
    expect(event.defaultPrevented).toBe(true);
    expect(ask).not.toHaveBeenCalled();
  });

  it("leaves ordinary clicks to the editor", () => {
    const { handled, event } = click(`<p>texto</p>`, "p");
    expect(handled).toBe(false);
    expect(event.defaultPrevented).toBe(false);
  });
});
