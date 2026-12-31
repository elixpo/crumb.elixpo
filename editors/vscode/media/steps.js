// Shared pieces of the step rows, the queue and the agent map. The DOM helpers
// take the document to build with, so the tests can pass a small stand-in.
// Agent text is only ever set as text.
(function (root) {
  "use strict";

  /** The dot a status draws: running, waiting, done, failed or stopped. */
  const DOT = {
    pending: "running",
    in_progress: "running",
    running: "running",
    waiting_for_approval: "waiting",
    completed: "done",
    done: "done",
    failed: "failed",
    cancelled: "stopped",
    skipped: "stopped",
  };

  function dotState(status) {
    return DOT[status] || "stopped";
  }

  function dotClass(status) {
    return "step-dot " + dotState(status);
  }

  const DOT_LABEL = {
    running: "Running",
    waiting: "Waiting for approval",
    done: "Done",
    failed: "Failed",
    stopped: "Stopped",
  };

  /** A small status dot; `update` it with the next status. */
  function dotNode(doc, status) {
    const dot = doc.createElement("span");
    dot.setAttribute("role", "img");
    setDot(dot, status);
    return dot;
  }

  function setDot(dot, status) {
    const state = dotState(status);
    dot.className = dotClass(status);
    dot.setAttribute("aria-label", DOT_LABEL[state]);
    dot.title = DOT_LABEL[state];
  }

  /** The lines of a text; a final line break does not start another line. */
  function textLines(text) {
    if (!text) {
      return [];
    }
    const lines = String(text).split(/\r\n|\r|\n/);
    if (lines[lines.length - 1] === "") {
      lines.pop();
    }
    return lines;
  }

  /** Lines added and removed between two texts, after their shared start and end. */
  function diffStats(oldText, newText) {
    const before = textLines(oldText);
    const after = textLines(newText);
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
    return {
      before,
      after,
      head,
      tail,
      added: after.length - head - tail,
      removed: before.length - head - tail,
    };
  }

  /** Lines added and removed across an ACP tool call's diffs. */
  function diffTotals(diffs) {
    let added = 0;
    let removed = 0;
    for (const diff of diffs || []) {
      const stats = diffStats(diff.oldText, diff.newText);
      added += stats.added;
      removed += stats.removed;
    }
    return { added, removed };
  }

  const STEP_NAMES = {
    read: "Read",
    list: "List",
    search: "Search",
    edit: "Edit",
    write: "Write",
    execute: "Bash",
    fetch: "Fetch",
    delete: "Delete",
    move: "Move",
    think: "Plan",
    agent: "Agent",
    memory: "Memory",
    skill: "Skill",
  };

  /** The short name at the start of a step row, such as `Bash` or `Edit`. */
  function stepName(key, toolName) {
    const name = String(toolName || "");
    if (key === "execute" && /powershell|pwsh/i.test(name)) {
      return "PowerShell";
    }
    if (STEP_NAMES[key]) {
      return STEP_NAMES[key];
    }
    const plain = name
      .replace(/^mcp__/, "")
      .replace(/__/g, " · ")
      .replace(/_+/g, " ")
      .trim();
    return plain ? plain[0].toUpperCase() + plain.slice(1) : "Tool";
  }

  /** `3 steps · +12 −4 lines`, the line a folded turn shows. */
  function foldSummary(steps, added, removed) {
    const parts = [`${steps} ${steps === 1 ? "step" : "steps"}`];
    if (added || removed) {
      parts.push(`+${added} −${removed} lines`);
    }
    return parts.join(" · ");
  }

  const COPY = "Copy";
  const COPIED = "Copied";

  /** A button that copies `text` exactly and says so for a moment. */
  function copyButton(doc, text, write, delay) {
    const button = doc.createElement("button");
    button.type = "button";
    button.className = "copy-button";
    button.textContent = COPY;
    button.title = "Copy command";
    button.setAttribute("aria-label", "Copy command");
    let timer = null;
    button.addEventListener("click", (event) => {
      event?.stopPropagation?.();
      return Promise.resolve(write(button.crumbText ?? text)).then(() => {
        button.textContent = COPIED;
        button.classList.add("copied");
        clearTimeout(timer);
        timer = setTimeout(() => {
          button.textContent = COPY;
          button.classList.remove("copied");
        }, delay ?? 1500);
      });
    });
    return button;
  }

  /** A read-only block with the command and its copy button. */
  function commandBlock(doc, command, write) {
    const block = doc.createElement("div");
    block.className = "command-block";
    const pre = doc.createElement("pre");
    pre.className = "command";
    const code = doc.createElement("code");
    code.textContent = command;
    pre.appendChild(code);
    const copy = copyButton(doc, command, write);
    block.append(pre, copy);
    block.crumbSet = (next) => {
      code.textContent = next;
      copy.crumbText = next;
    };
    return block;
  }

  /** A message waiting for its turn, drawn in a dashed box until Crumb takes it. */
  function queuedNode(doc, item, post, closeIcon) {
    const row = doc.createElement("li");
    row.className = "queued";
    row.dataset.id = String(item.id);
    const text = doc.createElement("span");
    text.className = "queued-text";
    text.textContent = item.text;
    text.title = item.text;
    const now = doc.createElement("button");
    now.type = "button";
    now.className = "queued-now";
    now.textContent = "Send now";
    now.title = "Stop the current turn and send this now";
    now.addEventListener("click", () => post({ type: "queue", action: "now", id: item.id }));
    const remove = doc.createElement("button");
    remove.type = "button";
    remove.className = "queued-remove";
    remove.title = "Remove from the queue";
    remove.setAttribute("aria-label", "Remove queued message");
    if (closeIcon) {
      remove.appendChild(closeIcon);
    } else {
      remove.textContent = "×";
    }
    remove.addEventListener("click", () => post({ type: "queue", action: "remove", id: item.id }));
    row.append(text, now, remove);
    return row;
  }

  /** `41s` or `3m 05s`. */
  function elapsed(ms) {
    const seconds = Math.max(0, Math.floor((ms || 0) / 1000));
    return seconds >= 60 ? `${Math.floor(seconds / 60)}m ${String(seconds % 60).padStart(2, "0")}s` : `${seconds}s`;
  }

  /** `950`, `12.4k`, `1.2m`. */
  function tokens(count) {
    if (count >= 1_000_000) {
      return `${(count / 1_000_000).toFixed(1)}m`;
    }
    if (count >= 1_000) {
      return `${(count / 1_000).toFixed(1)}k`;
    }
    return String(count);
  }

  const STATUS_WORD = {
    running: "running",
    waiting_for_approval: "needs approval",
    done: "finished",
    failed: "failed",
    cancelled: "stopped",
  };

  function statusWord(status) {
    return STATUS_WORD[status] || status;
  }

  const api = {
    dotState,
    dotClass,
    dotNode,
    setDot,
    textLines,
    diffStats,
    diffTotals,
    stepName,
    foldSummary,
    copyButton,
    commandBlock,
    queuedNode,
    elapsed,
    tokens,
    statusWord,
    COPY,
    COPIED,
  };
  if (typeof module !== "undefined" && module.exports) {
    module.exports = api;
  } else {
    root.crumbSteps = api;
  }
})(typeof window !== "undefined" ? window : globalThis);
