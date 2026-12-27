// The customizations window behind the gear: what Crumb reads for this project
// and the settings it is running with.

import { randomBytes } from "crypto";
import * as os from "os";
import * as vscode from "vscode";
import { ConfigRow, crumbCommand } from "./chatView";

interface Item {
  name: string;
  scope: "Project" | "Yours";
  uri: vscode.Uri;
}

interface Section {
  id: string;
  title: string;
  icon: string;
  about: string;
  where: string;
  action: "new" | "browse" | "open";
  items: Item[];
}

/** The chat's side of the configuration table. */
export interface ConfigSource {
  configuration(): ConfigRow[];
  changeSetting(id: string): Promise<void>;
}

type FromPage =
  | { type: "open"; section: string; index: number }
  | { type: "action"; section: string }
  | { type: "ask"; text: string }
  | { type: "setting"; id: string }
  | { type: "extensionSettings" }
  | { type: "refresh" };

const NAME = /^[a-z0-9][a-z0-9-]{0,63}$/;

export class Customizations {
  private panel?: vscode.WebviewPanel;
  private sections: Section[] = [];

  constructor(
    private readonly root: () => string,
    private readonly ask: (text: string) => void,
    private readonly extensionUri: vscode.Uri,
    private readonly config: ConfigSource,
  ) {}

  /** Opens in its own window, since an extension cannot draw a modal dialog. */
  async show(): Promise<void> {
    if (this.panel) {
      this.panel.reveal();
      await this.refresh();
      return;
    }
    const media = vscode.Uri.joinPath(this.extensionUri, "media");
    const panel = vscode.window.createWebviewPanel("crumb.customize", "Crumb Customizations", vscode.ViewColumn.Active, {
      enableScripts: true,
      localResourceRoots: [media],
      retainContextWhenHidden: true,
    });
    this.panel = panel;
    panel.iconPath = vscode.Uri.joinPath(media, "icon.png");
    panel.webview.onDidReceiveMessage((message: FromPage) => void this.receive(message));
    panel.onDidDispose(() => (this.panel = undefined));
    const webview = panel.webview;
    const uri = (file: string) => webview.asWebviewUri(vscode.Uri.joinPath(media, file)).toString();
    const nonce = randomBytes(24).toString("base64url");
    webview.html = `<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="UTF-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src ${webview.cspSource}; img-src ${webview.cspSource}; script-src 'nonce-${nonce}'">
<meta name="viewport" content="width=device-width, initial-scale=1.0">
<link rel="stylesheet" href="${uri("customize.css")}">
<title>Crumb Customizations</title>
</head>
<body data-panda="${uri("icon.png")}">
<nav id="nav" aria-label="Sections"></nav>
<main id="page"></main>
<script nonce="${nonce}" src="${uri("icons.js")}"></script>
<script nonce="${nonce}" src="${uri("customize.js")}"></script>
</body>
</html>`;
    await vscode.commands.executeCommand("workbench.action.moveEditorToNewWindow");
  }

  private async refresh(): Promise<void> {
    const project = vscode.Uri.file(this.root());
    const home = vscode.Uri.file(os.homedir());
    const both = async (folder: string, entry: (name: string, type: vscode.FileType) => string | undefined) => {
      const found: Item[] = [];
      for (const [base, scope] of [[project, "Project"], [home, "Yours"]] as const) {
        const directory = vscode.Uri.joinPath(base, ".crumb", folder);
        for (const [name, type] of await list(directory)) {
          const file = entry(name, type);
          if (file) {
            found.push({ name: name.replace(/\.md$/, ""), scope, uri: vscode.Uri.joinPath(directory, file) });
          }
        }
      }
      return found;
    };
    const markdown = (name: string, type: vscode.FileType) =>
      type === vscode.FileType.File && name.endsWith(".md") ? name : undefined;
    const instructions: Item[] = [];
    for (const name of ["AGENTS.md", "CLAUDE.md"]) {
      const uri = vscode.Uri.joinPath(project, name);
      if (await exists(uri)) {
        instructions.push({ name, scope: "Project", uri });
      }
    }
    const config = vscode.Uri.joinPath(project, ".crumb", "agent.json");
    const settings = await readJson(config);
    const named = (name: string): Item => ({ name, scope: "Project", uri: config });
    // Only names are read from agent.json; commands and keys stay in the file.
    const servers = Array.isArray(settings?.mcp_servers)
      ? settings.mcp_servers.map((server: { id?: unknown }) => named(String(server?.id ?? "server")))
      : [];
    const hooks = Object.entries((settings?.hooks as Record<string, unknown>) ?? {})
      .filter(([, value]) => (Array.isArray(value) ? value.length > 0 : Boolean(value)))
      .map(([name]) => named(name));
    const section = (
      id: string,
      title: string,
      icon: string,
      about: string,
      where: string,
      action: Section["action"],
      items: Item[],
    ): Section => ({ id, title, icon, about, where, action, items });
    this.sections = [
      section("agents", "Agents", "agent", "Specialists with their own prompt and tools, for Crumb to hand work to.", ".crumb/agents/<name>.md", "new", await both("agents", markdown)),
      section(
        "skills",
        "Skills",
        "spark",
        "Know-how and scripts Crumb loads only when a task calls for them.",
        ".crumb/skills/<name>/SKILL.md",
        "new",
        await both("skills", (name, type) => (type === vscode.FileType.Directory ? `${name}/SKILL.md` : undefined)),
      ),
      section("instructions", "Instructions", "book", "Standing guidance every session in this project follows.", "AGENTS.md", "new", instructions),
      section("commands", "Prompts", "terminal", "Your own / commands for requests you repeat.", ".crumb/commands/<name>.md", "new", await both("commands", markdown)),
      section("hooks", "Hooks", "hook", "Your commands, run at set points in a turn.", ".crumb/agent.json", "open", hooks),
      section("mcp", "MCP Servers", "plug", "External tools and data over the Model Context Protocol.", ".crumb/agent.json", "open", servers),
      section("plugins", "Plugins", "box", "Packages installed from the Crumb marketplace.", ".crumb/packages/", "browse", await both("packages", (name, type) => (type === vscode.FileType.Directory ? name : undefined))),
    ];
    void this.panel?.webview.postMessage({
      folder: this.root(),
      config: this.config.configuration(),
      sections: this.sections.map((entry) => ({
        ...entry,
        items: entry.items.map(({ name, scope }) => ({ name, scope })),
      })),
    });
  }

  private async receive(message: FromPage): Promise<void> {
    switch (message.type) {
      case "refresh":
        await this.refresh();
        return;
      case "ask": {
        const text = String(message.text).trim();
        if (text) {
          this.ask(`Help me customize Crumb for this project: ${text}`);
        }
        return;
      }
      case "setting":
        await this.config.changeSetting(String(message.id));
        await this.refresh();
        return;
      case "extensionSettings":
        await vscode.commands.executeCommand("crumb.openSettings");
        return;
    }
    const section = this.sections.find((candidate) => candidate.id === message.section);
    if (!section) {
      return;
    }
    if (message.type === "open") {
      const item = section.items[message.index];
      if (item) {
        await vscode.window.showTextDocument(item.uri);
      }
    } else if (section.action === "new") {
      await this.create(section.id);
      await this.refresh();
    } else if (section.action === "browse") {
      const terminal = vscode.window.createTerminal({ name: "Crumb marketplace", shellPath: crumbCommand(), cwd: this.root() });
      terminal.show();
      terminal.sendText("/marketplace");
    } else {
      const config = vscode.Uri.joinPath(vscode.Uri.file(this.root()), ".crumb", "agent.json");
      if (await exists(config)) {
        await vscode.window.showTextDocument(config);
      } else {
        void vscode.window.showInformationMessage("This project has no .crumb/agent.json yet. Run crumb here to set it up.");
      }
    }
  }

  private async create(kind: string): Promise<void> {
    const project = vscode.Uri.file(this.root());
    let uri = vscode.Uri.joinPath(project, "AGENTS.md");
    let text = "# Instructions\n\n";
    if (kind !== "instructions") {
      const name = await vscode.window.showInputBox({
        prompt: "Name (lowercase letters, digits and dashes)",
        validateInput: (value) => (NAME.test(value) ? undefined : "Use lowercase letters, digits and dashes."),
      });
      if (!name || !NAME.test(name)) {
        return;
      }
      const path = kind === "skills" ? ["skills", name, "SKILL.md"] : [kind, `${name}.md`];
      uri = vscode.Uri.joinPath(project, ".crumb", ...path);
      text =
        kind === "commands"
          ? "---\ndescription: What this command does\n---\n\n"
          : `---\nname: ${name}\ndescription: When to use this\n---\n\n`;
    }
    if (!(await exists(uri))) {
      await vscode.workspace.fs.writeFile(uri, Buffer.from(text, "utf8"));
    }
    await vscode.window.showTextDocument(uri);
  }
}

async function exists(uri: vscode.Uri): Promise<boolean> {
  try {
    await vscode.workspace.fs.stat(uri);
    return true;
  } catch {
    return false;
  }
}

async function list(uri: vscode.Uri): Promise<[string, vscode.FileType][]> {
  try {
    return await vscode.workspace.fs.readDirectory(uri);
  } catch {
    return [];
  }
}

async function readJson(uri: vscode.Uri): Promise<Record<string, unknown> | undefined> {
  try {
    return JSON.parse(Buffer.from(await vscode.workspace.fs.readFile(uri)).toString("utf8"));
  } catch {
    return undefined;
  }
}
