// The `@` file suggestions. Typing `@` at the start of a word opens the shared
// suggestion popup (suggest.js) above the message box; what follows the `@`
// filters it. The extension ranks the workspace's files and never lists
// secret files; only the answer to the newest request is shown. Picking a
// file takes the `@query` out of the message and attaches the file as a
// chip; the last row opens the full file picker instead.
(function () {
  "use strict";

  const form = document.getElementById("composer");
  const input = document.getElementById("input");
  /** Typing pauses this long before the extension is asked. */
  const DEBOUNCE_MS = 80;
  const { mentionQuery, requestTracker, createPopup } = window.crumbSuggest;
  const requests = requestTracker();
  /** The mention being completed: where its `@` is and what follows it. */
  let mention = null;
  let timer = null;

  const popup = createPopup({
    id: "file-menu",
    label: "Files",
    heading: "Files",
    form,
    input,
    onPick: pick,
    onClose: () => {
      clearTimeout(timer);
      requests.cancel();
    },
  });

  function stop() {
    mention = null;
    popup.close();
    clearTimeout(timer);
    requests.cancel();
  }

  function refresh() {
    const found = mentionQuery(input.value, input.selectionEnd);
    if (!found || input.selectionStart !== input.selectionEnd) {
      stop();
      return;
    }
    if (mention && mention.start === found.start && mention.query === found.query) {
      return;
    }
    mention = found;
    clearTimeout(timer);
    timer = setTimeout(() => {
      window.crumbPost({ type: "fileSuggest", query: found.query, id: requests.next() });
    }, DEBOUNCE_MS);
  }

  /** Takes the `@query` out of the message, then attaches the file or opens the picker. */
  function pick(row) {
    if (mention) {
      const end = mention.start + 1 + mention.query.length;
      input.value = input.value.slice(0, mention.start) + input.value.slice(end);
      input.setSelectionRange(mention.start, mention.start);
    }
    stop();
    input.focus();
    input.dispatchEvent(new Event("input", { bubbles: true }));
    window.crumbPost(row.browse ? { type: "pickContext" } : { type: "attachSuggested", path: row.path });
  }

  input.addEventListener("input", refresh);
  input.addEventListener("click", refresh);
  input.addEventListener("blur", () => {
    mention = null;
  });

  window.addEventListener("message", (event) => {
    const message = event.data;
    if (!message) {
      return;
    }
    if (message.type === "fileSuggestions") {
      if (!mention || !requests.accepts(message.id) || !Array.isArray(message.items)) {
        return;
      }
      const rows = message.items
        .filter((item) => item && typeof item.name === "string" && typeof item.path === "string")
        .map((item) => ({ icon: "file", name: item.name, detail: item.folder || "", path: item.path }));
      rows.push({ icon: "search", name: "Browse files…", detail: "", browse: true, className: "suggest-browse" });
      popup.show(rows, 0);
    } else if (message.type === "reset" || message.type === "user") {
      stop();
    }
  });
})();
