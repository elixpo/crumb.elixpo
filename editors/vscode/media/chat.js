// The Crumb chat webview. Everything the agent sends is shown as text or
// through the small Markdown renderer below, which escapes HTML first.
(function () {
  "use strict";

  const vscode = acquireVsCodeApi();
  const log = document.getElementById("log");
  const form = document.getElementById("composer");
  const input = document.getElementById("input");
  const send = document.getElementById("send");
  const stop = document.getElementById("stop");

  /** The block the next chunk of each kind is added to. */
  let current = null;
  const tools = new Map();
  let busy = false;
  let renderQueued = false;
  const dirty = new Set();

  function atBottom() {
    return log.scrollHeight - log.scrollTop - log.clientHeight < 40;
  }

  function append(node) {
    const follow = atBottom();
    log.appendChild(node);
    if (follow) {
      log.scrollTop = log.scrollHeight;
    }
  }

  function element(tag, className, text) {
    const node = document.createElement(tag);
    if (className) {
      node.className = className;
    }
    if (text !== undefined) {
      node.textContent = text;
    }
    return node;
  }

  function welcome() {
    const node = element("div", "welcome");
    node.appendChild(element("p", "", "Ask Crumb to explain, change or run something in this workspace."));
    node.appendChild(element("p", "hint", "Crumb asks before it edits files or runs commands."));
    log.appendChild(node);
  }

  function addUser(text) {
    current = null;
    log.querySelector(".welcome")?.remove();
    append(element("div", "message user", text));
  }

  function addChunk(kind, text) {
    if (kind === "user") {
      addUserChunk(text);
      return;
    }
    if (!current || current.kind !== kind) {
      if (kind === "thought") {
        const details = element("details", "thought");
        details.appendChild(element("summary", "", "Thinking"));
        const body = element("div", "markdown");
        details.appendChild(body);
        append(details);
        current = { kind, body, text: "" };
      } else {
        const body = element("div", "message assistant markdown");
        append(body);
        current = { kind, body, text: "" };
      }
    }
    current.text += text;
    dirty.add(current);
    scheduleRender();
  }

  /** A replayed user message; consecutive chunks join into one bubble. */
  function addUserChunk(text) {
    if (current && current.kind === "user") {
      current.text += text;
      current.body.textContent = current.text;
      return;
    }
    addUser(text);
    current = { kind: "user", body: log.lastElementChild, text };
  }

  function scheduleRender() {
    if (renderQueued) {
      return;
    }
    renderQueued = true;
    requestAnimationFrame(() => {
      renderQueued = false;
      const follow = atBottom();
      for (const block of dirty) {
        block.body.innerHTML = renderMarkdown(block.text);
      }
      dirty.clear();
      if (follow) {
        log.scrollTop = log.scrollHeight;
      }
    });
  }

  const STATUS_LABEL = {
    pending: "Waiting",
    in_progress: "Running",
    completed: "Done",
    failed: "Failed",
  };

  function updateTool(update) {
    let tool = tools.get(update.id);
    if (!tool) {
      const details = element("details", "tool");
      const summary = element("summary");
      const status = element("span", "status");
      const title = element("span", "title");
      summary.append(status, title);
      const files = element("ul", "files");
      const output = element("pre", "output");
      details.append(summary, files, output);
      tool = { details, status, title, files, output };
      tools.set(update.id, tool);
      current = null;
      append(details);
    }
    if (update.title) {
      tool.title.textContent = update.title;
    }
    if (update.status) {
      tool.status.textContent = STATUS_LABEL[update.status] || update.status;
      tool.details.dataset.status = update.status;
    }
    if (update.files) {
      tool.files.replaceChildren(...update.files.map((file) => element("li", "", file)));
    }
    if (update.output !== undefined) {
      tool.output.textContent = update.output;
    }
  }

  const STOP_NOTE = {
    cancelled: "Stopped.",
    max_tokens: "The reply reached the length limit.",
    max_turn_requests: "Crumb reached its step limit for this turn.",
    refusal: "The model declined to answer.",
  };

  function endTurn(reason) {
    current = null;
    const note = STOP_NOTE[reason];
    if (note) {
      append(element("div", "notice info", note));
    }
  }

  function notice(level, text) {
    current = null;
    append(element("div", "notice " + level, text));
  }

  function setBusy(value) {
    busy = value;
    send.disabled = value;
    stop.hidden = !value;
  }

  function reset() {
    current = null;
    tools.clear();
    dirty.clear();
    log.replaceChildren();
    welcome();
  }

  // ---- Markdown -------------------------------------------------------------

  function escapeHtml(text) {
    return text
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/"/g, "&quot;")
      .replace(/'/g, "&#39;");
  }

  /** Inline Markdown on text that is already escaped. */
  function inline(text) {
    const codes = [];
    let out = text.replace(/`([^`]+)`/g, (_, code) => {
      codes.push(code);
      return "\u0000" + (codes.length - 1) + "\u0000";
    });
    out = out
      .replace(/\*\*([^*]+)\*\*/g, "<strong>$1</strong>")
      .replace(/(^|[^*])\*([^*\s][^*]*)\*/g, "$1<em>$2</em>")
      .replace(/\[([^\]]+)\]\((https?:\/\/[^\s)]+)\)/g, '<a href="$2">$1</a>');
    return out.replace(/\u0000(\d+)\u0000/g, (_, index) => "<code>" + codes[Number(index)] + "</code>");
  }

  function renderMarkdown(source) {
    const lines = source.split("\n");
    const html = [];
    let paragraph = [];
    let list = null;

    function flushParagraph() {
      if (paragraph.length) {
        html.push("<p>" + paragraph.map(inline).join("<br>") + "</p>");
        paragraph = [];
      }
    }
    function flushList() {
      if (list) {
        html.push("<" + list.tag + ">" + list.items.map((item) => "<li>" + inline(item) + "</li>").join("") + "</" + list.tag + ">");
        list = null;
      }
    }

    for (let index = 0; index < lines.length; index++) {
      const line = escapeHtml(lines[index]);
      const fence = /^\s*(`{3,}|~{3,})\s*([\w+#.-]*)/.exec(lines[index]);
      if (fence) {
        flushParagraph();
        flushList();
        const marker = fence[1];
        const code = [];
        index++;
        while (index < lines.length) {
          const close = /^\s*(`{3,}|~{3,})\s*$/.exec(lines[index]);
          if (close && close[1][0] === marker[0] && close[1].length >= marker.length) {
            break;
          }
          code.push(escapeHtml(lines[index]));
          index++;
        }
        const label = fence[2] ? ' data-lang="' + escapeHtml(fence[2]) + '"' : "";
        html.push("<pre" + label + "><code>" + code.join("\n") + "</code></pre>");
        continue;
      }
      const heading = /^(#{1,6})\s+(.*)$/.exec(line);
      if (heading) {
        flushParagraph();
        flushList();
        const level = Math.min(heading[1].length + 2, 6);
        html.push("<h" + level + ">" + inline(heading[2]) + "</h" + level + ">");
        continue;
      }
      const bullet = /^\s*[-*+]\s+(.*)$/.exec(line);
      const numbered = /^\s*\d+[.)]\s+(.*)$/.exec(line);
      if (bullet || numbered) {
        flushParagraph();
        const tag = bullet ? "ul" : "ol";
        if (list && list.tag !== tag) {
          flushList();
        }
        if (!list) {
          list = { tag, items: [] };
        }
        list.items.push((bullet || numbered)[1]);
        continue;
      }
      if (/^\s*$/.test(line)) {
        flushParagraph();
        flushList();
        continue;
      }
      if (/^\s*(-{3,}|\*{3,})\s*$/.test(line)) {
        flushParagraph();
        flushList();
        html.push("<hr>");
        continue;
      }
      flushList();
      paragraph.push(line);
    }
    flushParagraph();
    flushList();
    return html.join("");
  }

  // ---- Wiring -----------------------------------------------------------------

  function submit() {
    const text = input.value;
    if (busy || !text.trim()) {
      return;
    }
    input.value = "";
    vscode.postMessage({ type: "prompt", text });
  }

  form.addEventListener("submit", (event) => {
    event.preventDefault();
    submit();
  });
  input.addEventListener("keydown", (event) => {
    if (event.key === "Enter" && !event.shiftKey && !event.isComposing) {
      event.preventDefault();
      submit();
    } else if (event.key === "Escape" && busy) {
      event.preventDefault();
      vscode.postMessage({ type: "cancel" });
    }
  });
  stop.addEventListener("click", () => vscode.postMessage({ type: "cancel" }));

  window.addEventListener("message", (event) => {
    const message = event.data;
    switch (message.type) {
      case "user":
        addUser(message.text);
        break;
      case "chunk":
        addChunk(message.kind, message.text);
        break;
      case "tool":
        updateTool(message);
        break;
      case "turnEnd":
        endTurn(message.stopReason);
        break;
      case "notice":
        notice(message.level, message.text);
        break;
      case "busy":
        setBusy(message.busy);
        break;
      case "reset":
        reset();
        break;
    }
  });

  welcome();
  input.focus();
  vscode.postMessage({ type: "ready" });
})();
