// The customizations page. Names come from files, so they are only set as text.
(function () {
  "use strict";

  const vscode = acquireVsCodeApi();
  const nav = document.getElementById("nav");
  const page = document.getElementById("page");
  let sections = [];
  let open = "overview";
  let draft = "";

  const VERB = { new: "New", browse: "Browse", open: "Configure" };

  function element(tag, className, text) {
    const node = document.createElement(tag);
    node.className = className;
    if (text !== undefined) {
      node.textContent = text;
    }
    return node;
  }

  function button(className, text, onClick) {
    const node = element("button", className, text);
    node.type = "button";
    node.addEventListener("click", onClick);
    return node;
  }

  function go(id) {
    open = id;
    draw();
  }

  function action(section) {
    return button("primary", `${VERB[section.action]}…`, () => vscode.postMessage({ type: "action", section: section.id }));
  }

  function overview() {
    page.append(
      element("h1", "", "Crumb Customizations"),
      element("p", "about", "Tailor how Crumb works on your project."),
    );
    const form = element("form", "ask");
    const input = element("input", "");
    input.placeholder = "Customize your agent: describe your project and how you work";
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
    const grid = element("div", "grid");
    for (const section of sections) {
      const card = element("article", "card");
      card.append(button("title", section.title, () => go(section.id)), element("p", "about", section.about), action(section));
      grid.append(card);
    }
    page.append(form, grid);
  }

  function detail(section) {
    page.append(element("h1", "", section.title), element("p", "about", section.about), action(section));
    const list = element("ul", "items");
    section.items.forEach((name, index) => {
      const row = element("li", "");
      row.append(button("item", name, () => vscode.postMessage({ type: "open", section: section.id, index })));
      list.append(row);
    });
    if (!section.items.length) {
      list.append(element("li", "about", "Nothing here yet."));
    }
    page.append(list);
  }

  function draw() {
    const entry = (id, title, count) => {
      const node = button(id === open ? "on" : "", title, () => go(id));
      if (count) {
        node.append(element("span", "count", String(count)));
      }
      return node;
    };
    nav.replaceChildren(
      entry("overview", "Overview"),
      ...sections.map((section) => entry(section.id, section.title, section.items.length)),
    );
    page.replaceChildren();
    const section = sections.find((candidate) => candidate.id === open);
    if (section) {
      detail(section);
    } else {
      overview();
    }
  }

  window.addEventListener("message", (event) => {
    sections = event.data.sections;
    draw();
  });
})();
