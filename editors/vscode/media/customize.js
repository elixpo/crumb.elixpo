// The customizations window. Names come from files, so they are only set as text.
(function () {
  "use strict";

  const vscode = acquireVsCodeApi();
  const nav = document.getElementById("nav");
  const page = document.getElementById("page");
  const icon = window.crumbIcon;
  let sections = [];
  let config = [];
  let folder = "";
  let open = "overview";
  let draft = "";

  const VERB = { new: "New", browse: "Browse marketplace", open: "Edit configuration" };
  const IDEAS = [
    "Add a code review agent for this repository",
    "Write instructions from how this project is built and tested",
    "Make a /release command for my release steps",
  ];

  function element(tag, className, text) {
    const node = document.createElement(tag);
    node.className = className || "";
    if (text !== undefined) {
      node.textContent = text;
    }
    return node;
  }

  function button(className, text, onClick, name) {
    const node = element("button", className);
    node.type = "button";
    if (name) {
      node.appendChild(icon(name));
    }
    node.appendChild(element("span", "", text));
    node.addEventListener("click", onClick);
    return node;
  }

  function go(id) {
    open = id;
    draw();
    window.scrollTo(0, 0);
  }

  function action(section) {
    return button(
      "primary",
      section.action === "new" ? `New ${section.title.replace(/s$/, "").toLowerCase()}` : VERB[section.action],
      () => vscode.postMessage({ type: "action", section: section.id }),
      section.action === "new" ? "plus" : undefined,
    );
  }

  function header(title, about) {
    const node = element("header", "head");
    const panda = element("img");
    panda.src = document.body.dataset.panda;
    panda.alt = "";
    const text = element("div");
    text.append(element("h1", "", title), element("p", "about", about));
    node.append(panda, text);
    return node;
  }

  function askForm() {
    const form = element("form", "ask");
    const input = element("input");
    input.placeholder = "Describe your project and how you like to work";
    input.setAttribute("aria-label", "Ask Crumb to customize itself");
    input.value = draft;
    input.addEventListener("input", () => (draft = input.value));
    const send = element("button", "primary", "Ask Crumb");
    form.append(input, send);
    form.addEventListener("submit", (event) => {
      event.preventDefault();
      vscode.postMessage({ type: "ask", text: input.value });
      draft = "";
      input.value = "";
    });
    const ideas = element("div", "ideas");
    ideas.append(
      ...IDEAS.map((idea) =>
        button("idea", idea, () => {
          draft = idea;
          input.value = idea;
          input.focus();
        }),
      ),
    );
    const node = element("section", "hero");
    node.append(form, ideas);
    return node;
  }

  function overview() {
    page.append(header("Crumb Customizations", `Teach Crumb how you work. Project: ${folder}`), askForm());
    const grid = element("div", "grid");
    for (const section of sections) {
      const card = element("article", "card");
      const title = element("div", "card-head");
      title.append(
        button("title", section.title, () => go(section.id), section.icon),
        element("span", "number", String(section.items.length)),
      );
      card.append(title, element("p", "about", section.about), element("code", "", section.where), action(section));
      grid.append(card);
    }
    page.append(grid);
  }

  function detail(section) {
    const count = section.items.length;
    page.append(header(section.title, section.about));
    const bar = element("div", "bar");
    bar.append(element("span", "about", `${count} ${count === 1 ? "entry" : "entries"} · ${section.where}`), action(section));
    const list = element("ul", "items");
    section.items.forEach((item, index) => {
      const row = element("li");
      const open = button("item", item.name, () => vscode.postMessage({ type: "open", section: section.id, index }), section.icon);
      open.appendChild(element("span", "scope", item.scope));
      row.append(open);
      list.append(row);
    });
    if (!count) {
      list.append(element("li", "empty", "Nothing here yet. Create one, or ask Crumb to do it from the overview."));
    }
    page.append(bar, list);
  }

  function configuration() {
    page.append(header("Configuration", "What Crumb is running with right now."));
    for (const group of [...new Set(config.map((row) => row.group))]) {
      const table = element("table");
      for (const row of config.filter((candidate) => candidate.group === group)) {
        const line = element("tr");
        const change = element("td", "change");
        if (row.setting) {
          change.append(button("link", "Change", () => vscode.postMessage({ type: "setting", id: row.setting })));
        }
        line.append(element("th", "", row.name), element("td", "", row.value), change);
        table.append(line);
      }
      page.append(element("h2", "", group), table);
    }
    page.append(button("primary", "Open extension settings", () => vscode.postMessage({ type: "extensionSettings" })));
  }

  function draw() {
    const entry = (id, title, name, count) => {
      const node = button(id === open ? "on" : "", title, () => go(id), name);
      if (count !== undefined) {
        node.append(element("span", "count", String(count)));
      }
      return node;
    };
    nav.replaceChildren(
      entry("overview", "Overview", "spark"),
      ...sections.map((section) => entry(section.id, section.title, section.icon, section.items.length)),
      entry("config", "Configuration", "tools"),
    );
    page.replaceChildren();
    const section = sections.find((candidate) => candidate.id === open);
    if (section) {
      detail(section);
    } else if (open === "config") {
      configuration();
    } else {
      overview();
    }
  }

  window.addEventListener("message", (event) => {
    ({ sections, config, folder } = event.data);
    draw();
  });
  // Files change outside this window, so reload when it gets the focus again.
  window.addEventListener("focus", () => vscode.postMessage({ type: "refresh" }));
  vscode.postMessage({ type: "refresh" });
})();
