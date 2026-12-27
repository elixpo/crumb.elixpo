// The Crumb chat webview. Everything the agent sends is shown as text or
// through the Markdown renderer in markdown.js, which escapes HTML first.
(function () {
  "use strict";

  const vscode = acquireVsCodeApi();
  // pickers.js posts through this; a webview can acquire the API only once.
  window.crumbPost = (message) => vscode.postMessage(message);
  const log = document.getElementById("log");
  const form = document.getElementById("composer");
  const input = document.getElementById("input");
  const send = document.getElementById("send");
  const stop = document.getElementById("stop");
  const sendMore = document.getElementById("sendMore");
  const links = window.crumbLinks;
  const { escapeHtml, renderMarkdown } = window.crumbMarkdown;

  /** Attached context, shown as chips above the message box. */
  const chips = element("div", "chips");
  const addContext = element("button", "context-add");
  addContext.type = "button";
  addContext.append(window.crumbIcon("paperclip"), element("span", "", "Add context"));
  addContext.addEventListener("click", () => vscode.postMessage({ type: "attach" }));
  chips.appendChild(addContext);
  form.insertBefore(chips, input);
  let firstTime = false;
  let chipCount = 0;
  /** Where the `@` that opened the picker was typed. */
  let atPosition = -1;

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

  const STARTERS = [
    ["book", "Give me a tour of this project", "Give me a short tour of this project."],
    ["check", "Review my uncommitted changes", "/review"],
    ["spark", "Set up AGENTS.md for this project", "/init"],
    ["tools", "Customize how I work", "/customize"],
  ];

  function welcome() {
    const node = element("div", "welcome");
    const panda = element("img");
    panda.src = document.body.dataset.panda;
    panda.alt = "";
    const title = firstTime ? "Hi, I'm Crumb!" : "What shall we bake today?";
    const text = firstTime
      ? "Nice to meet you. I'm the little panda who reads, edits and runs code with you. The mode picker below sets how much I may do on my own."
      : "Ask me to explain, change or run something in this workspace.";
    const starters = element("div", "starters");
    for (const [name, label, prompt] of STARTERS) {
      const starter = element("button", "starter");
      starter.type = "button";
      starter.append(window.crumbIcon(name), element("span", "", label));
      starter.addEventListener("click", () => vscode.postMessage({ type: "prompt", text: prompt }));
      starters.appendChild(starter);
    }
    node.append(panda, element("h1", "", title), element("p", "", text), starters);
    node.appendChild(element("p", "hint", "@ attaches a file · / runs a command"));
    log.appendChild(node);
  }

  function addUser(text, attachments) {
    current = null;
    log.querySelector(".welcome")?.remove();
    const node = element("div", "message user");
    const body = element("div", "user-text", text);
    node.appendChild(body);
    if (attachments && attachments.length) {
      const list = element("div", "attached");
      for (const label of attachments) {
        list.appendChild(element("span", "chip", label));
      }
      node.appendChild(list);
    }
    append(node);
    if (body.scrollHeight > body.clientHeight + 4) {
      body.classList.add("clipped");
      const more = element("button", "link", "Show more");
      more.type = "button";
      more.addEventListener("click", () => {
        const open = body.classList.toggle("open");
        more.textContent = open ? "Show less" : "Show more";
      });
      body.after(more);
    }
  }

  function setChips(items) {
    chipCount = items.length;
    chips.replaceChildren(
      addContext,
      ...items.map((item) => {
        const chip = element("span", "chip " + item.kind, item.label);
        chip.title = item.detail;
        const remove = element("button", "chip-remove");
        remove.type = "button";
        remove.appendChild(window.crumbIcon("close"));
        remove.dataset.remove = item.id;
        remove.setAttribute("aria-label", "Remove " + item.label);
        chip.appendChild(remove);
        return chip;
      }),
    );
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
      current.body.querySelector(".user-text").textContent = current.text;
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
        block.body.innerHTML = links.linkify(renderMarkdown(block.text));
        window.crumbHighlight.decorate(block.body);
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
      const diffs = element("div");
      details.append(summary, files, diffs, output);
      tool = { details, status, title, files, diffs, output };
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
      tool.files.replaceChildren(
        ...update.files.map((file) => {
          const item = element("li");
          const link = element("a", "file-link", file);
          link.href = "#";
          link.dataset.path = file;
          item.appendChild(link);
          return item;
        }),
      );
    }
    if (update.output !== undefined) {
      tool.output.innerHTML = links.linkify(escapeHtml(update.output));
    }
    if (update.diffs) {
      tool.diffs.replaceChildren(...update.diffs.map(diffBlock));
    }
  }

  /** The changed middle of a file, with three lines of context around it. */
  function diffBlock(diff) {
    const before = diff.oldText ? diff.oldText.split("\n") : [];
    const after = diff.newText.split("\n");
    let head = 0;
    while (head < before.length && head < after.length && before[head] === after[head]) {
      head++;
    }
    let tail = 0;
    while (
      tail < before.length - head &&
      tail < after.length - head &&
      before[before.length - 1 - tail] === after[after.length - 1 - tail]
    ) {
      tail++;
    }
    const node = element("div", "diff");
    node.appendChild(element("div", "path", diff.path));
    const add = (lines, className, sign) => {
      for (const line of lines.slice(0, 400)) {
        node.appendChild(element("div", className, sign + line));
      }
    };
    add(before.slice(Math.max(0, head - 3), head), "", "  ");
    add(before.slice(head, before.length - tail), "del", "- ");
    add(after.slice(head, after.length - tail), "add", "+ ");
    add(after.slice(after.length - tail, after.length - tail + 3), "", "  ");
    return node;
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
    stop.hidden = !value;
    send.title = value ? "Add to the current turn (Enter), queue (Alt+Enter)" : "Send (Enter)";
    sendMore.hidden = !value;
  }

  function reset() {
    current = null;
    tools.clear();
    dirty.clear();
    log.replaceChildren();
    firstTime = false;
    welcome();
  }

  // Shared with approvals.js, which draws approval cards and diff links.
  window.crumbChat = {
    vscode,
    element,
    input,
    addBlock(node) {
      current = null;
      append(node);
    },
    toolBlock(id) {
      return tools.get(id)?.details;
    },
  };

  // ---- Wiring -----------------------------------------------------------------

  /** While a turn runs, `how` says whether to steer it, queue or replace it. */
  function submit(how) {
    const text = input.value;
    if (!text.trim() && !chipCount) {
      return;
    }
    input.value = "";
    grow();
    vscode.postMessage(busy ? { type: "followUp", text, how: how || "steer" } : { type: "prompt", text });
  }

  function grow() {
    input.style.height = "auto";
    input.style.height = input.scrollHeight + "px";
  }

  form.addEventListener("submit", (event) => {
    event.preventDefault();
    submit();
  });
  input.addEventListener("keydown", (event) => {
    if (event.key === "Enter" && !event.shiftKey && !event.isComposing) {
      event.preventDefault();
      submit(event.altKey ? "queue" : undefined);
    } else if (event.key === "Escape" && busy) {
      event.preventDefault();
      vscode.postMessage({ type: "cancel" });
    }
  });
  stop.addEventListener("click", () => vscode.postMessage({ type: "cancel" }));
  input.addEventListener("input", grow);
  document.getElementById("slash").addEventListener("click", () => {
    input.focus();
    if (!input.value.startsWith("/")) {
      input.value = "/" + input.value;
    }
    input.setSelectionRange(1, 1);
    input.dispatchEvent(new Event("input"));
  });
  document.getElementById("attach").addEventListener("click", () => vscode.postMessage({ type: "attach" }));
  sendMore.addEventListener("click", () => {
    window.crumbMenu(
      "send",
      "While Crumb works",
      [
        { value: "steer", name: "Add to the current turn", description: "Enter" },
        { value: "queue", name: "Queue for after this turn", description: "Alt+Enter" },
        { value: "now", name: "Stop and send now" },
      ],
      "steer",
      submit,
    );
  });
  // A pasted image is attached; pasted text goes into the box as usual.
  input.addEventListener("paste", (event) => {
    for (const item of event.clipboardData?.items ?? []) {
      const file = item.type.startsWith("image/") ? item.getAsFile() : null;
      if (!file) {
        continue;
      }
      event.preventDefault();
      const reader = new FileReader();
      reader.onload = () => {
        const data = String(reader.result).split(",")[1];
        vscode.postMessage({ type: "image", data, mimeType: file.type });
      };
      reader.readAsDataURL(file);
    }
  });

  // Typing `@` at the start of a word opens the extension's picker.
  input.addEventListener("input", (event) => {
    if (event.inputType !== "insertText" || event.data !== "@") {
      return;
    }
    const at = input.selectionStart - 1;
    if (at === 0 || /\s/.test(input.value[at - 1])) {
      atPosition = at;
      vscode.postMessage({ type: "pickContext" });
    }
  });
  chips.addEventListener("click", (event) => {
    const button = event.target.closest("button[data-remove]");
    if (button) {
      vscode.postMessage({ type: "removeContext", id: button.dataset.remove });
    }
  });
  log.addEventListener("click", (event) => {
    const link = event.target.closest("a.file-link");
    if (!link) {
      return;
    }
    event.preventDefault();
    vscode.postMessage({
      type: "openFile",
      path: link.dataset.path,
      line: link.dataset.line,
      col: link.dataset.col,
      endLine: link.dataset.endLine,
    });
  });

  /** Drops the `@` that opened the picker once something was attached. */
  function contextPicked(picked) {
    if (picked && atPosition >= 0 && input.value[atPosition] === "@") {
      input.value = input.value.slice(0, atPosition) + input.value.slice(atPosition + 1);
      input.setSelectionRange(atPosition, atPosition);
    }
    atPosition = -1;
  }

  window.addEventListener("message", (event) => {
    const message = event.data;
    switch (message.type) {
      case "welcome":
        firstTime = message.firstTime;
        if (log.querySelector(".welcome")) {
          log.replaceChildren();
          welcome();
        }
        break;
      case "user":
        addUser(message.text, message.attachments);
        break;
      case "context":
        setChips(message.items);
        break;
      case "contextPicked":
        contextPicked(message.picked);
        break;
      case "focusInput":
        input.focus();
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
  // After every script has run, so none of them misses a message.
  document.addEventListener("DOMContentLoaded", () => vscode.postMessage({ type: "ready" }));
})();
