// The Crumb chat sidebar: a webview that talks to one `crumb acp` process.

import * as os from "os";
import * as vscode from "vscode";
import {
  AgentConnection,
  PermissionAnswer,
  PermissionRequest,
  SessionInfo,
  SessionUpdate,
  TextContent,
  ToolCallContent,
} from "./acpClient";
import { announceTurnEnd, openSession, pickSession } from "./sessions";

/** Messages the extension posts to the webview. */
type ToWebview =
  | { type: "user"; text: string }
  | { type: "chunk"; kind: "message" | "thought" | "user"; text: string }
  | { type: "tool"; id: string; title?: string; kind?: string; status?: string; output?: string; files?: string[] }
  | { type: "turnEnd"; stopReason: string }
  | { type: "notice"; level: "info" | "error"; text: string }
  | { type: "busy"; busy: boolean }
  | { type: "reset" };

/** Messages the webview posts to the extension. */
type FromWebview =
  | { type: "ready" }
  | { type: "prompt"; text: string }
  | { type: "cancel" }
  | { type: "newSession" };

/** The chat block each kind of message chunk goes to. */
const CHUNK_KINDS = {
  user_message_chunk: "user",
  agent_message_chunk: "message",
  agent_thought_chunk: "thought",
} as const;

/** Tool output kept for the view; the agent's own context is not limited. */
const MAX_TOOL_OUTPUT = 20_000;
/** Messages held while the view is not showing yet. */
const MAX_QUEUED = 5_000;

export class ChatViewProvider implements vscode.WebviewViewProvider, vscode.Disposable {
  static readonly viewType = "crumb.chat";

  private view?: vscode.WebviewView;
  private ready = false;
  private queued: ToWebview[] = [];
  private connection?: AgentConnection;
  private starting?: Promise<AgentConnection>;
  private sessionId?: string;
  /** The folder the current session belongs to. */
  private sessionCwd?: string;
  private busy = false;

  constructor(
    private readonly context: vscode.ExtensionContext,
    private readonly log: vscode.OutputChannel,
  ) {}

  resolveWebviewView(view: vscode.WebviewView): void {
    this.view = view;
    this.ready = false;
    const media = vscode.Uri.joinPath(this.context.extensionUri, "media");
    view.webview.options = { enableScripts: true, localResourceRoots: [media] };
    view.webview.html = this.html(view.webview, media);
    view.webview.onDidReceiveMessage((message: FromWebview) => this.receive(message));
    view.onDidDispose(() => {
      this.view = undefined;
      this.ready = false;
    });
  }

  newSession(): void {
    if (this.busy) {
      this.cancel();
      this.post({ type: "notice", level: "info", text: "Stopping the current turn. Start a new session once it ends." });
      return;
    }
    const previous = this.sessionId;
    this.sessionId = undefined;
    this.sessionCwd = undefined;
    this.post({ type: "reset" });
    if (previous && this.connection && !this.connection.isClosed) {
      this.connection.closeSession(previous).catch((error: unknown) => this.log.appendLine(describe(error)));
    }
  }

  /** Continues an earlier session, showing its conversation when Crumb can replay it. */
  async resumeSession(): Promise<void> {
    if (this.busy) {
      void vscode.window.showInformationMessage("Crumb is running a turn. Stop it or wait for it to end first.");
      return;
    }
    const cwd = workspaceFolder();
    let picked: SessionInfo | undefined;
    try {
      picked = await pickSession(await this.agent(), cwd, this.sessionId);
    } catch (error) {
      this.post({ type: "notice", level: "error", text: withHint(describe(error)) });
      return;
    }
    if (picked) {
      await this.openSessionById(picked.sessionId, cwd);
    }
  }

  /**
   * Opens a session by id in `cwd`, from the picker or a `vscode://` link.
   * `cwd` must be a workspace folder the caller has checked.
   */
  async openSessionById(sessionId: string, cwd: string): Promise<void> {
    void vscode.commands.executeCommand("crumb.chat.focus");
    if (this.busy) {
      void vscode.window.showInformationMessage("Crumb is running a turn. Stop it or wait for it to end first.");
      return;
    }
    if (sessionId === this.sessionId && cwd === this.sessionCwd) {
      return;
    }
    try {
      const agent = await this.agent();
      if (this.busy) {
        return;
      }
      const previous = this.sessionId;
      // Replayed messages are for the new session, so take it first.
      this.sessionId = sessionId;
      this.sessionCwd = cwd;
      this.post({ type: "reset" });
      this.setBusy(true);
      if (previous && previous !== sessionId) {
        await agent.closeSession(previous).catch((error: unknown) => this.log.appendLine(describe(error)));
      }
      if (!(await openSession(agent, sessionId, cwd))) {
        const text = "Resumed the session. This crumb cannot show earlier messages; update Crumb to see them.";
        this.post({ type: "notice", level: "info", text });
      }
    } catch (error) {
      this.sessionId = undefined;
      this.sessionCwd = undefined;
      this.post({ type: "notice", level: "error", text: withHint(describe(error)) });
    } finally {
      this.setBusy(false);
    }
  }

  /**
   * Closes the session here and continues it with `crumb --resume <id>` in
   * an integrated terminal in the session's folder.
   */
  async continueInTerminal(): Promise<void> {
    const sessionId = this.sessionId;
    if (!sessionId) {
      void vscode.window.showInformationMessage(
        "There is no session to continue yet. Send a message or resume a session first.",
      );
      return;
    }
    if (this.busy) {
      void vscode.window.showInformationMessage("Crumb is running a turn. Stop it or wait for it to end first.");
      return;
    }
    const cwd = this.sessionCwd ?? workspaceFolder();
    this.sessionId = undefined;
    this.sessionCwd = undefined;
    this.post({ type: "reset" });
    this.post({ type: "notice", level: "info", text: `Session ${sessionId} continues in the terminal.` });
    // Close it here first so the terminal is the only place it runs.
    if (this.connection && !this.connection.isClosed) {
      await this.connection.closeSession(sessionId).catch((error: unknown) => this.log.appendLine(describe(error)));
    }
    const terminal = vscode.window.createTerminal({
      name: "Crumb",
      cwd,
      shellPath: crumbCommand(),
      shellArgs: ["--resume", sessionId],
    });
    terminal.show();
  }

  cancel(): void {
    if (this.busy && this.sessionId && this.connection && !this.connection.isClosed) {
      this.connection.cancel(this.sessionId);
    }
  }

  signIn(): void {
    const terminal = vscode.window.createTerminal({
      name: "Crumb sign-in",
      shellPath: crumbCommand(),
      shellArgs: ["auth", "login"],
    });
    terminal.show();
  }

  dispose(): void {
    this.connection?.dispose();
    this.connection = undefined;
  }

  private receive(message: FromWebview): void {
    switch (message.type) {
      case "ready":
        this.ready = true;
        for (const queued of this.queued.splice(0)) {
          void this.view?.webview.postMessage(queued);
        }
        this.post({ type: "busy", busy: this.busy });
        break;
      case "prompt":
        void this.prompt(message.text);
        break;
      case "cancel":
        this.cancel();
        break;
      case "newSession":
        this.newSession();
        break;
    }
  }

  private post(message: ToWebview): void {
    if (this.view && this.ready) {
      void this.view.webview.postMessage(message);
    } else if (this.queued.length < MAX_QUEUED) {
      this.queued.push(message);
    }
  }

  private setBusy(busy: boolean): void {
    this.busy = busy;
    this.post({ type: "busy", busy });
  }

  private async prompt(raw: string): Promise<void> {
    const text = raw.trim();
    if (!text || this.busy) {
      return;
    }
    this.setBusy(true);
    this.post({ type: "user", text });
    try {
      const agent = await this.agent();
      if (!this.sessionId) {
        const cwd = workspaceFolder();
        this.sessionId = await agent.newSession(cwd);
        this.sessionCwd = cwd;
      }
      const stopReason = await agent.prompt(this.sessionId, text);
      this.post({ type: "turnEnd", stopReason });
      announceTurnEnd(this.view?.visible === true, stopReason);
    } catch (error) {
      this.post({ type: "notice", level: "error", text: withHint(describe(error)) });
      announceTurnEnd(this.view?.visible === true, describe(error), true);
    } finally {
      this.setBusy(false);
    }
  }

  /** The running agent, started on first use. */
  private agent(): Promise<AgentConnection> {
    if (this.connection && !this.connection.isClosed) {
      return Promise.resolve(this.connection);
    }
    if (!this.starting) {
      this.starting = this.start().finally(() => {
        this.starting = undefined;
      });
    }
    return this.starting;
  }

  private async start(): Promise<AgentConnection> {
    const command = crumbCommand();
    this.log.appendLine(`Starting ${command} acp`);
    const connection: AgentConnection = new AgentConnection(command, workspaceFolder(), {
      update: (sessionId, update) => this.update(sessionId, update),
      requestPermission: (request) => askPermission(request),
      log: (line) => this.log.appendLine(line),
      exited: (reason) => this.exited(connection, reason),
    });
    this.connection = connection;
    try {
      const version = String(this.context.extension.packageJSON.version ?? "0.0.0");
      const info = await connection.initialize(version);
      this.log.appendLine(`Connected to ${info.agentInfo?.title ?? "Crumb"} ${info.agentInfo?.version ?? ""}`.trim());
      return connection;
    } catch (error) {
      connection.dispose();
      throw error;
    }
  }

  private exited(connection: AgentConnection, reason: string): void {
    this.log.appendLine(reason);
    if (connection !== this.connection) {
      return;
    }
    this.connection = undefined;
    this.sessionId = undefined;
    this.sessionCwd = undefined;
    // A failed start is reported by the prompt that tried it.
    if (this.busy) {
      return;
    }
    this.post({ type: "notice", level: "error", text: `${reason} Send a message to start it again.` });
  }

  private update(sessionId: string, update: SessionUpdate): void {
    if (sessionId !== this.sessionId) {
      return;
    }
    switch (update.sessionUpdate) {
      case "user_message_chunk":
      case "agent_message_chunk":
      case "agent_thought_chunk": {
        const text = (update.content as TextContent | undefined)?.text;
        if (text) {
          const kind = CHUNK_KINDS[update.sessionUpdate as keyof typeof CHUNK_KINDS];
          this.post({ type: "chunk", kind, text });
        }
        break;
      }
      case "tool_call":
      case "tool_call_update": {
        if (!update.toolCallId) {
          break;
        }
        const content = Array.isArray(update.content) ? update.content : undefined;
        const files = [
          ...(update.locations ?? []).map((location) => location.path),
          ...(content ?? []).flatMap((block) => (block.type === "diff" && block.path ? [block.path] : [])),
        ];
        this.post({
          type: "tool",
          id: update.toolCallId,
          title: update.title,
          kind: update.kind,
          status: update.status,
          output: content ? toolOutput(content) : undefined,
          files: files.length ? [...new Set(files)] : undefined,
        });
        break;
      }
      default:
        // Plans and command lists come in a later version.
        break;
    }
  }

  private html(webview: vscode.Webview, media: vscode.Uri): string {
    const nonce = makeNonce();
    const script = webview.asWebviewUri(vscode.Uri.joinPath(media, "chat.js"));
    const style = webview.asWebviewUri(vscode.Uri.joinPath(media, "chat.css"));
    const csp = [
      "default-src 'none'",
      `style-src ${webview.cspSource}`,
      `img-src ${webview.cspSource} data:`,
      `script-src 'nonce-${nonce}'`,
    ].join("; ");
    return `<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="UTF-8">
<meta http-equiv="Content-Security-Policy" content="${csp}">
<meta name="viewport" content="width=device-width, initial-scale=1.0">
<link rel="stylesheet" href="${style}">
<title>Crumb</title>
</head>
<body>
<main id="log" aria-live="polite"></main>
<form id="composer">
<textarea id="input" rows="3" placeholder="Ask Crumb… (Enter to send, Shift+Enter for a new line)" aria-label="Message"></textarea>
<div class="actions">
<button type="button" id="stop" hidden>Stop</button>
<button type="submit" id="send">Send</button>
</div>
</form>
<script nonce="${nonce}" src="${script}"></script>
</body>
</html>`;
  }
}

/** A basic approval prompt until the chat shows approval cards. */
async function askPermission(request: PermissionRequest): Promise<PermissionAnswer> {
  const call = request.toolCall;
  const detail = permissionDetail(call);
  const names = request.options.map((option) => option.name);
  const picked = await vscode.window.showWarningMessage(
    `Crumb wants to run ${call.title ?? "a tool"}.`,
    { modal: true, detail },
    ...names,
  );
  return request.options.find((option) => option.name === picked)?.optionId;
}

function permissionDetail(call: SessionUpdate): string | undefined {
  const input = call.rawInput as { command?: unknown } | undefined;
  if (input && typeof input.command === "string") {
    return input.command;
  }
  const content = Array.isArray(call.content) ? call.content : [];
  const files = content.flatMap((block) => (block.type === "diff" && block.path ? [block.path] : []));
  return files.length ? `Changes ${files.join(", ")}` : undefined;
}

function toolOutput(content: ToolCallContent[]): string {
  const parts = content.flatMap((block) => {
    if (block.type === "content" && block.content?.text) {
      return [block.content.text];
    }
    if (block.type === "diff" && block.path) {
      return [`Edited ${block.path}`];
    }
    return [];
  });
  const text = parts.join("\n");
  return text.length > MAX_TOOL_OUTPUT ? `${text.slice(0, MAX_TOOL_OUTPUT)}\n… (cut)` : text;
}

/** The `crumb` executable from the setting, else from PATH. */
export function crumbCommand(): string {
  const configured = vscode.workspace.getConfiguration("crumb").get<string>("path", "").trim();
  if (!configured) {
    return "crumb";
  }
  return configured.replace(/^~(?=$|[\\/])/, os.homedir());
}

function workspaceFolder(): string {
  const folder = vscode.workspace.workspaceFolders?.find((candidate) => candidate.uri.scheme === "file");
  return folder?.uri.fsPath ?? os.homedir();
}

function describe(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

function withHint(message: string): string {
  return /sign in|log ?in|auth|credential|api key|unauthori[sz]ed/i.test(message)
    ? `${message}\nRun "Crumb: Sign In" from the Command Palette to connect your account.`
    : message;
}

function makeNonce(): string {
  const characters = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
  let nonce = "";
  for (let index = 0; index < 32; index++) {
    nonce += characters.charAt(Math.floor(Math.random() * characters.length));
  }
  return nonce;
}
