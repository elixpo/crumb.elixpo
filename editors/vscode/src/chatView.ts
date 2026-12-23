// The Crumb chat sidebar: a webview that talks to one `crumb acp` process.

import * as os from "os";
import * as vscode from "vscode";
import {
  AgentConnection,
  PermissionAnswer,
  PermissionRequest,
  SessionUpdate,
  TextContent,
  ToolCallContent,
} from "./acpClient";
import { ApprovalFromWebview, ApprovalToWebview, Approvals, CHAT_GROUP } from "./approvals";

/** Messages the extension posts to the webview. */
type ToWebview =
  | { type: "user"; text: string }
  | { type: "chunk"; kind: "message" | "thought"; text: string }
  | { type: "tool"; id: string; title?: string; kind?: string; status?: string; output?: string; files?: string[] }
  | { type: "turnEnd"; stopReason: string }
  | { type: "notice"; level: "info" | "error"; text: string }
  | { type: "busy"; busy: boolean }
  | { type: "reset" }
  | ApprovalToWebview;

/** Messages the webview posts to the extension. */
type FromWebview =
  | { type: "ready" }
  | { type: "prompt"; text: string }
  | { type: "cancel" }
  | { type: "newSession" }
  | ApprovalFromWebview;

/** Handlers for a session that runs beside the chat, such as an inline ask. */
export interface SideHandlers {
  update(update: SessionUpdate): void;
  requestPermission(request: PermissionRequest): Promise<PermissionAnswer>;
}

/** A session of its own on the chat's `crumb acp`, from `beginSideSession`. */
export interface SideSession {
  sessionId: string;
  connection: AgentConnection;
  /** Closes the session and lets the chat send again. */
  end(): void;
}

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
  private busy = false;
  /** Sessions beside the chat's own, by id. */
  private readonly side = new Map<string, SideHandlers>();
  /** Whether a side session holds the agent; `crumb acp` runs one turn at a time. */
  private sideBusy = false;
  readonly approvals = new Approvals({
    post: (message) => this.post(message),
    visible: () => this.view?.visible === true,
    show: () => void vscode.commands.executeCommand(`${ChatViewProvider.viewType}.focus`),
  });

  constructor(
    private readonly context: vscode.ExtensionContext,
    private readonly log: vscode.OutputChannel,
  ) {}

  async reveal(): Promise<void> {
    await vscode.commands.executeCommand(`${ChatViewProvider.viewType}.focus`);
  }

  /**
   * Starts a session of its own on the chat's `crumb acp`, for a turn the
   * chat does not show. Crumb runs one turn at a time per process, so this
   * fails while the chat is answering, and the chat waits for `end`.
   */
  async beginSideSession(handlers: SideHandlers): Promise<SideSession> {
    if (this.busy) {
      throw new Error("Crumb is answering in the chat. Wait for it or stop it, then ask again.");
    }
    if (this.sideBusy) {
      throw new Error("Crumb is already working on an inline ask.");
    }
    this.sideBusy = true;
    try {
      const connection = await this.agent();
      const sessionId = await connection.newSession(workspaceFolder());
      this.side.set(sessionId, handlers);
      let ended = false;
      return {
        sessionId,
        connection,
        end: () => {
          if (ended) {
            return;
          }
          ended = true;
          this.side.delete(sessionId);
          this.sideBusy = false;
          if (!connection.isClosed) {
            connection.closeSession(sessionId).catch((error: unknown) => this.log.appendLine(describe(error)));
          }
        },
      };
    } catch (error) {
      this.sideBusy = false;
      throw error;
    }
  }

  /** Shows a side session's answer in the chat. It is not part of the chat's session. */
  showSideAnswer(heading: string, answer: string): void {
    this.post({ type: "user", text: heading });
    this.post({ type: "chunk", kind: "message", text: answer });
    this.post({ type: "turnEnd", stopReason: "end_turn" });
    void this.reveal();
  }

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
      this.approvals.cancelAll(CHAT_GROUP);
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
    this.approvals.reset();
    this.post({ type: "reset" });
    if (previous && this.connection && !this.connection.isClosed) {
      this.connection.closeSession(previous).catch((error: unknown) => this.log.appendLine(describe(error)));
    }
  }

  cancel(): void {
    // Crumb drops its waiting approvals on cancel; close their cards too.
    this.approvals.cancelAll(CHAT_GROUP);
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
    this.approvals.dispose();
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
      case "approve":
      case "reviewDiff":
      case "viewDiff":
        this.approvals.receive(message);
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
    if (this.sideBusy) {
      this.post({ type: "user", text });
      this.post({
        type: "notice",
        level: "info",
        text: "Crumb is working on an inline ask. Wait for it or cancel it, then send again.",
      });
      return;
    }
    this.setBusy(true);
    this.post({ type: "user", text });
    try {
      const agent = await this.agent();
      if (!this.sessionId) {
        this.sessionId = await agent.newSession(workspaceFolder());
      }
      const stopReason = await agent.prompt(this.sessionId, [{ type: "text", text }]);
      this.post({ type: "turnEnd", stopReason });
    } catch (error) {
      this.post({ type: "notice", level: "error", text: withHint(describe(error)) });
    } finally {
      this.approvals.cancelAll(CHAT_GROUP);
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
      update: (sessionId, update) => {
        const side = this.side.get(sessionId);
        if (side) {
          side.update(update);
        } else {
          this.update(sessionId, update);
        }
      },
      requestPermission: (request) => {
        if (request.sessionId === this.sessionId) {
          return this.approvals.ask(request);
        }
        return this.side.get(request.sessionId)?.requestPermission(request) ?? Promise.resolve(undefined);
      },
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
    this.approvals.cancelAll();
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
      case "agent_message_chunk":
      case "agent_thought_chunk": {
        const text = (update.content as TextContent | undefined)?.text;
        if (text) {
          const kind = update.sessionUpdate === "agent_message_chunk" ? "message" : "thought";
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
        this.approvals.toolUpdate(update);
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
    const approvalScript = webview.asWebviewUri(vscode.Uri.joinPath(media, "approvals.js"));
    const approvalStyle = webview.asWebviewUri(vscode.Uri.joinPath(media, "approvals.css"));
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
<link rel="stylesheet" href="${approvalStyle}">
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
<script nonce="${nonce}" src="${approvalScript}"></script>
</body>
</html>`;
  }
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

export function describe(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

export function withHint(message: string): string {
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
