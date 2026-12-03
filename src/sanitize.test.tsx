// @vitest-environment jsdom
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import tauriConf from "../src-tauri/tauri.conf.json";
import { NoteCard } from "./components/NoteCard";
import { sanitizeNoteHtml } from "./sanitize";
import type { Note } from "./types";

const note = (contentHtml: string): Note => ({
  id: "n1",
  title: "Título",
  contentHtml,
  plainText: "",
  color: "yellow",
  tags: [],
  pinned: false,
  archived: false,
  deletedAt: null,
  attachments: [],
  createdAt: "2026-01-01T00:00:00Z",
  updatedAt: "2026-01-01T00:00:00Z",
  revision: 1,
});

const renderCard = (contentHtml: string, isDragSource: boolean) => {
  const noop = () => {};
  return renderToStaticMarkup(
    <NoteCard
      vaultId="v"
      note={note(contentHtml)}
      theme="classic"
      customColors={[]}
      index={0}
      inTrash={false}
      isFloatingOpen={false}
      isDragSource={isDragSource}
      onOpen={noop}
      onDetachSticky={noop}
      onTogglePin={noop}
      onToggleArchive={noop}
      onMoveToTrash={noop}
      onRestore={noop}
      onDeletePermanent={noop}
    />
  );
};

describe("sanitizeNoteHtml", () => {
  it.each([
    `<img src=x onerror="alert(1)">`,
    `<script>alert(1)</script>`,
    `<svg onload="alert(1)"><script>alert(1)</script></svg>`,
    `<p onclick="alert(1)">x</p>`,
    `<iframe srcdoc="<script>alert(1)</script>"></iframe>`,
    `<a href="javascript:alert(1)">x</a>`,
    `<a href="java&#10;script:alert(1)">x</a>`,
    `<form action="https://evil.example"><input name=q></form>`,
    `<math><mtext><table><mglyph><style><img src=x onerror=alert(1)>`,
    `<p style="background:url(https://evil.example/t.gif)">x</p>`,
    `<link rel=stylesheet href="https://evil.example/a.css">`,
  ])("neutralizes %s", (html) => {
    const root = document.createElement("div");
    root.innerHTML = sanitizeNoteHtml(html);
    expect(root.querySelector("img,script,svg,math,iframe,form,link,style,object,embed")).toBeNull();
    for (const el of root.querySelectorAll("*")) {
      for (const { name, value } of el.attributes) {
        expect(name.startsWith("on") || name === "style").toBe(false);
        expect(value.replace(/\s/g, "").toLowerCase()).not.toContain("javascript:");
      }
    }
  });

  it("keeps everything the editor produces", () => {
    const html =
      `<h1>a</h1><h2>b</h2><p><strong>c</strong> <em>d</em> <u>e</u> <s>f</s> <code>g</code><br></p>` +
      `<ul data-type="taskList"><li data-type="taskItem" data-checked="true"><label><input type="checkbox" checked="checked"><span></span></label><div><p>feito</p></div></li></ul>` +
      `<ol start="3"><li><p>x</p></li></ol><ul><li><p>y</p></li></ul>` +
      `<blockquote><p>z</p></blockquote><pre><code>let a = 1;</code></pre><hr>` +
      `<p><a href="https://example.com" target="_blank" rel="noopener noreferrer nofollow">link</a></p>`;
    const normalize = (value: string) => {
      const root = document.createElement("div");
      root.innerHTML = value;
      return root;
    };
    expect(normalize(sanitizeNoteHtml(html)).isEqualNode(normalize(html))).toBe(true);
  });
});

describe("NoteCard", () => {
  it.each([false, true])("never inserts raw note HTML (drag source: %s)", (isDragSource) => {
    const markup = renderCard(`<p>ok</p><img src=x onerror="alert(1)">`, isDragSource);
    expect(markup).toContain("<p>ok</p>");
    expect(markup).not.toContain("onerror");
  });
});

describe("Content Security Policy", () => {
  const { csp } = tauriConf.app.security;

  it("only runs the app's own scripts and only talks to the app's backend", () => {
    expect(csp["default-src"]).toBe("'self'");
    expect(csp["script-src"]).toBe("'self'");
    expect(csp["connect-src"]).not.toMatch(/https:|\*/);
    expect(csp["img-src"]).not.toMatch(/https?:|\*/);
  });
});
