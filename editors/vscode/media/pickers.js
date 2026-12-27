// The mode, model and effort pickers in the composer footer. Names and
// values come from the agent, so they are only ever set as text.
(function () {
  "use strict";

  const container = document.getElementById("pickers");
  const input = document.getElementById("input");
  let hasMode = false;

  /** chat.js owns the VS Code API; it is ready by the time the user acts. */
  function post(message) {
    if (typeof window.crumbPost === "function") {
      window.crumbPost(message);
    }
  }

  /** Crumb's mode names, shown as agent, edit and plan. */
  const MODE_NAMES = { Default: "Agent", "Accept edits": "Edit", Plan: "Plan" };
  const composer = document.getElementById("composer");
  const ICONS = { mode: "agent", model: "model", effort: "effort", context: "context", permissions: "shield", tools: "tools" };
  let openMenu = null;

  function closeMenu() {
    openMenu?.menu.remove();
    openMenu = null;
  }

  function node(tag, className, text) {
    const created = document.createElement(tag);
    created.className = className;
    if (text !== undefined) {
      created.textContent = text;
    }
    return created;
  }

  /** A popup list above the composer. */
  function showMenu(owner, title, choices, current, pick) {
    const reopen = openMenu?.owner !== owner;
    closeMenu();
    if (!reopen) {
      return;
    }
    const menu = node("div", "menu");
    menu.setAttribute("role", "menu");
    menu.appendChild(node("div", "title", title));
    let group = null;
    for (const choice of choices) {
      if (choice.group && choice.group !== group) {
        group = choice.group;
        menu.appendChild(node("div", "group", group));
      }
      const item = node("button", choice.value === current ? "on" : "", choice.name);
      item.type = "button";
      item.setAttribute("role", "menuitem");
      if (choice.description) {
        item.appendChild(node("small", "", choice.description));
      }
      item.addEventListener("click", () => {
        closeMenu();
        pick(choice.value);
        input.focus();
      });
      menu.appendChild(item);
    }
    composer.appendChild(menu);
    openMenu = { owner, menu };
    (menu.querySelector("button.on") || menu.querySelector("button"))?.focus();
  }
  window.crumbMenu = showMenu;

  document.addEventListener("click", (event) => {
    if (openMenu && !openMenu.menu.contains(event.target) && !event.target.closest(".drop, #sendMore")) {
      closeMenu();
    }
  });
  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape" && openMenu) {
      closeMenu();
      input.focus();
    }
  });

  function picker(view) {
    const choices = view.isMode
      ? view.choices.map((choice) => ({ ...choice, name: MODE_NAMES[choice.name] || choice.name }))
      : view.choices;
    const selected = choices.find((choice) => choice.value === view.value);
    const wrapper = node("span", "drop");
    const label = selected ? selected.name : view.name;
    const button = node("button", "");
    button.type = "button";
    button.title = `${view.name}: ${label}`;
    button.setAttribute("aria-label", button.title);
    button.append(window.crumbIcon(ICONS[view.id]), node("span", "", label), window.crumbIcon("chevron"));
    button.setAttribute("aria-haspopup", "menu");
    button.addEventListener("click", () => {
      showMenu(view.id, view.name, choices, view.value, (value) => post({ type: "pick", id: view.id, value }));
    });
    wrapper.appendChild(button);
    return wrapper;
  }

  function render(views) {
    closeMenu();
    container.replaceChildren(...views.map(picker));
    container.hidden = views.length === 0;
    hasMode = views.some((view) => view.isMode);
  }

  window.addEventListener("message", (event) => {
    const message = event.data;
    if (message && message.type === "pickers" && Array.isArray(message.pickers)) {
      render(message.pickers);
    }
  });

  // Shift+Tab in the message box cycles the mode, as in Crumb's terminal.
  // Tab still moves focus on; without modes, Shift+Tab keeps its usual job.
  input.addEventListener("keydown", (event) => {
    if (event.key === "Tab" && event.shiftKey && hasMode && !event.isComposing) {
      event.preventDefault();
      post({ type: "cycleMode" });
    }
  });
})();
