// Small pure helpers for the composer's controls: the open-file chip and the
// model pack label. chat.js and pickers.js use them in the webview; the tests
// load them with require().
(function (root) {
  "use strict";

  /** Longest open-file name shown before its middle gives way to "…". */
  const FILE_CHARS = 22;

  /**
   * `text` cut to `max` characters by dropping its middle, so a long file
   * name keeps its start and its extension: "agent_runti…me.rs".
   */
  function middleTruncate(text, max) {
    const chars = Array.from(String(text));
    if (chars.length <= max) {
      return chars.join("");
    }
    if (max <= 1) {
      return "…";
    }
    const tail = Math.floor((max - 1) / 2);
    const head = max - 1 - tail;
    return chars.slice(0, head).join("") + "…" + chars.slice(chars.length - tail).join("");
  }

  /**
   * What the open-file chip shows for the active editor's file `active`
   * ({name, path}, or nothing) given the attached context `items`. The file
   * counts as attached when a whole-file chip has its path; that chip is then
   * left out of the chip list, as the open-file chip already shows it.
   */
  function fileChipState(active, items) {
    const list = Array.isArray(items) ? items : [];
    if (!active || typeof active.name !== "string" || !active.name) {
      return { hidden: true, included: false, label: "", title: "", ariaLabel: "", shown: list };
    }
    const path = typeof active.path === "string" && active.path ? active.path : active.name;
    const attached = list.find((item) => item && item.kind === "file" && item.detail === path);
    const included = Boolean(attached);
    return {
      hidden: false,
      included,
      label: middleTruncate(active.name, FILE_CHARS),
      title: included
        ? `${path}\nAttached to the next message. Click to take it off.`
        : `${path}\nClick to attach this file to the next message.`,
      ariaLabel: included ? `Open file ${active.name}, attached. Remove from context` : `Attach open file ${active.name}`,
      shown: attached ? list.filter((item) => item !== attached) : list,
    };
  }

  /** A model pack's name without the trailing "Crumb": "Balanced Crumb" reads as "Balanced". */
  function packLabel(name) {
    const short = String(name).replace(/\s+(crumb|pack)$/i, "").trim();
    return short || String(name);
  }

  const api = { middleTruncate, fileChipState, packLabel, FILE_CHARS };
  if (typeof module !== "undefined" && module.exports) {
    module.exports = api;
    return;
  }
  root.crumbComposer = api;
})(typeof window !== "undefined" ? window : globalThis);
