// The customizations page behind the gear: the agents, skills, instructions,
// commands, hooks, MCP servers and plugins Crumb reads for this project.

import { randomBytes } from "crypto";
import * as os from "os";
import * as vscode from "vscode";
import { crumbCommand } from "./chatView";

interface Item {
  name: string;
  uri: vscode.Uri;
}

interface Section {
  id: string;
  title: string;
  about: string;
  action: "new" | "browse" | "open";
  items: Item[];
}

type FromPage =
  | { type: "open"; section: string; index: number }
  | { type: "action"; section: string }
  | { type: "ask"; text: string };

const NAME = /^[a-z0-9][a-z0-9-]{0,63}$/;

export class Customizations {
  private panel?: vscode.WebviewPanel;
  private sections: Section[] = [];

  constructor(
    private readonly root: () => string,
    private readonly ask: (text: string) => void,
    private readonly extensionUri: vscode.Uri,
  ) {}

  async show(): Promise<void> {
    if (!this.panel) {
      const media = vscode.Uri.joinPath(this.extensionUri, "media");
      this.panel = vscode.window.createWebviewPanel("crumb.customize", "Crumb Customizations", vscode.ViewColumn.Active, {
        enableScripts: true,
        localResourceRoots: [media],
      });
      this.panel.iconPath = vscode.Uri.joinPath(media, "icon.png");
      this.panel.webview.onDidReceiveMessage((message: FromPage) => void this.receive(message));
      this.panel.onDidDispose(() => (this.panel = undefined));
      const webview = this.panel.webview;
      const uri = (file: string) => webview.asWebviewUri(vscode.Uri.joinPath(media, file)).toString();
      const nonce = randomBytes(24).toString("base64url");
      webview.html = `<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="UTF-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src ${webview.cspSource}; script-src 'nonce-${nonce}'">
<meta name="viewport" content="width=device-width, initial-scale=1.0">
<link rel="stylesheet" href="${uri("customize.css")}">
<title>Crumb Customizations</title>
</head>
<body>
<nav id="nav"></nav>
<main id="page"></main>
<script nonce="${nonce}" src="${uri("customize.js")}"></script>
</body>
</html>`;
    }
    this.panel.reveal();
    await this.refresh();
  }

  private async refresh(): Promise<void> {
    const project = vscode.Uri.file(this.root());
    const home = vscode.Uri.file(os.homedir());
    const both = async (folder: string, entry: (name: string, type: vscode.FileType) => string | undefined) => {
      const found: Item[] = [];
      for (const [base, scope] of [[project, ""], [home, " (yours)"]] as const) {
        const directory = vscode.Uri.joinPath(base, ".crumb", folder);
        for (const [name, type] of await list(directory)) {
          const file = entry(name, type);
          if (file) {
            found.push({ name: name.replace(/\.md$/, "") + scope, uri: vscode.Uri.joinPath(directory, file) });
          }
        }
      }
      return found;
    };
    const markdown = (name: string, type: vscode.FileType) =>
      type === vscode.FileType.File && name.endsWith(".md") ? name : undefined;
    const folder = (name: string, type: vscode.FileType) => (type === vscode.FileType.Directory ? name : undefined);
    const instructions: Item[] = [];
    for (const name of ["AGENTS.md", "CLAUDE.md"]) {
      const uri = vscode.Uri.joinPath(project, name);
      if (await exists(uri)) {
        instructions.push({ name, uri });
      }
    }
    const config = vscode.Uri.joinPath(project, ".crumb", "agent.json");
    const settings = await readJson(config);
    const keys = (value: unknown): Item[] =>
      value && typeof value === "object" ? Object.keys(value).map((name) => ({ name, uri: config })) : [];
    const section = (id: string, title: string, about: string, action: Section["action"], items: Item[]): Section => ({
      id,
      title,
      about,
      action,
      items,
    });
    this.sections = [
      section("agents", "Agents", "Specialist sub-agents with their own prompt and tools.", "new", await both("agents", markdown)),
      section(
        "skills",
        "Skills",
        "Instructions and scripts Crumb loads when a task calls for them.",
        "new",
        await both("skills", (name, type) => (type === vscode.FileType.Directory ? `${name}/SKILL.md` : undefined)),
      ),
      section("instructions", "Instructions", "Standing guidance for every session in this project.", "new", instructions),
      section("commands", "Prompts", "Your own / commands.", "new", await both("commands", markdown)),
      section("hooks", "Hooks", "Your commands run at points in a turn.", "open", keys(settings?.hooks)),
      section("mcp", "MCP Servers", "External tools and data over the Model Context Protocol.", "open", keys(settings?.mcp_servers)),
      section("plugins", "Plugins", "Packages from the Crumb marketplace.", "browse", await both("packages", folder)),
    ];
    void this.panel?.webview.postMessage({
      sections: this.sections.map((entry) => ({ ...entry, items: entry.items.map((item) => item.name) })),
    });
  }

  private async receive(message: FromPage): Promise<void> {
    if (message.type === "ask") {
      const text = String(message.text).trim();
      if (text) {
        this.ask(`Help me customize Crumb for this project: ${text}`);
      }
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
