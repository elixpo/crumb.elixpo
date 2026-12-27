// The Crumb chat sidebar: a webview that talks to one `crumb acp` process.

import { randomBytes } from "crypto";
import * as os from "os";
import * as vscode from "vscode";
import { CurrentSession, SessionSource } from "./checkpointsView";
import {
  AgentConnection,
  InitializeResult,
  SessionSetup,
  PermissionAnswer,
  PermissionRequest,
  SessionInfo,
  SessionUpdate,
  TextContent,
  ToolCallContent,
} from "./acpClient";
import { ApprovalFromWebview, ApprovalToWebview, Approvals, CHAT_GROUP } from "./approvals";
import { ContextChip, ContextItem, ContextStore, contextBlocks, pickContext, selectionItem, activeEditor } from "./context";
import { attachMenu, mcpResources } from "./attach";
import { askQuestion, QuestionRequest } from "./ask";
import { screenshot } from "./capture";
import { ACTIONS, expandPrompt, parseSlash, PROMPTS } from "./slash";
import { AuthState, authState } from "./auth";
import { CHANGED, RUNNING, STOP, describeItem, isActive, parseSnapshot, runningMethods } from "./running";
import { FolderChoice, folderOf } from "./folder";
import { linkTarget, openLink } from "./links";
import { PickerView, SessionPickers } from "./pickers";
import { CommandLists, PlanEntry, SlashCommand, planEntries, slashCommands } from "./plan";
import { announceTurnEnd, openSession, pickSession } from "./sessions";
import { canEditHistory, HistoryFolder, loadHistory, workspacePaths } from "./history";

/** Messages the extension posts to the webview. */
type ToWebview =
  | { type: "user"; text: string; attachments?: string[] }
  | { type: "chunk"; kind: "message" | "thought" | "user"; text: string }
  | {
      type: "tool";
      id: string;
      title?: string;
      kind?: string;
      status?: string;
      output?: string;
      files?: string[];
      diffs?: { path: string; oldText?: string; newText: string }[];
    }
  | { type: "auth"; state: AuthState | "checking"; detail?: string }
  | { type: "usage"; used: number; size: number }
  | { type: "queue"; items: { id: number; text: string }[] }
  | { type: "running"; items: RunningCard[] }
  | { type: "memory"; proposals: unknown[]; entries: unknown[] }
  | { type: "openPanel"; name: "running" | "memory" }
  | { type: "history"; folders: HistoryFolder[]; canEdit: boolean }
  | { type: "openHistory" }
  | { type: "welcome"; firstTime: boolean }
  | { type: "turnEnd"; stopReason: string }
  | { type: "notice"; level: "info" | "error"; text: string }
  | { type: "busy"; busy: boolean }
  | { type: "pickers"; pickers: PickerView[] }
  | { type: "reset" }
  | ApprovalToWebview
  | { type: "context"; items: ContextChip[] }
  | { type: "contextPicked"; picked: boolean }
  | { type: "focusInput" }
  | { type: "plan"; entries: PlanEntry[] }
  | { type: "commands"; commands: SlashCommand[] }
  | { type: "showPlan" };

/** Messages the webview posts to the extension. */
type FromWebview =
  | { type: "ready" }
  | { type: "prompt"; text: string }
  | { type: "cancel" }
  | { type: "newSession" }
  | ApprovalFromWebview
  | { type: "pickContext" }
  | { type: "removeContext"; id: string }
  | { type: "openFile"; path?: unknown; line?: unknown; col?: unknown; endLine?: unknown }
  | { type: "pick"; id: string; value: string }
  | { type: "cycleMode" }
  | { type: "followUp"; text: string; how: "steer" | "queue" | "now" }
  | { type: "queue"; action: "now" | "remove"; id: number }
  | { type: "attach" }
  | { type: "image"; data: string; mimeType: string }
  | { type: "auth"; action: "browser" | "terminal" | "skip" | "check" | "install" | "path" }
  | { type: "panel"; name: "running" | "memory" }
  | { type: "stopItem"; id: string }
  | { type: "memory"; action: "accept" | "reject" | "forget"; id: string }
  | { type: "history"; action: HistoryAction; folder?: string; id?: string; title?: string };

type HistoryAction = "list" | "open" | "rename" | "archive" | "restore";

/** One configuration value shown on the customizations page. */
export interface ConfigRow {
  group: string;
  name: string;
  value: string;
  /** A session setting that can be changed from the page. */
  setting?: string;
}

/** One running item, as the webview draws it. */
interface RunningCard {
  id: string;
  name: string;
  kind: string;
  status: string;
  activity: string;
  meta: string;
  active: boolean;
}

const SKIP_SIGN_IN = "crumb.skipSignIn";
const WELCOMED = "crumb.welcomed";
const MAX_IMAGE_BASE64 = 14_000_000;
const IN_EDITOR = "<p>The chat is open in an editor tab. Close that tab to bring it back.</p>";

export const PANEL_TYPE = "crumb.chatPanel";

/** The chat block each kind of message chunk goes to. */
const CHUNK_KINDS = {
  user_message_chunk: "user",
  agent_message_chunk: "message",
  agent_thought_chunk: "thought",
} as const;

/** A running `crumb acp` and what it advertised. */
export interface AgentStarted {
  connection: AgentConnection;
  info: InitializeResult;
}

/** Handlers for a session that runs beside the chat, such as an inline ask. */
export interface SideHandlers {
  update(update: SessionUpdate): void;
  requestPermission(request: PermissionRequest): Promise<PermissionAnswer>;
}

/** `session/new` `_meta` key for a session whose every edit asks first. */
const ASK_EVERY_TIME = "com.elixpo.crumb/ask-every-time";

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

export class ChatViewProvider implements vscode.WebviewViewProvider, vscode.Disposable, SessionSource {
  static readonly viewType = "crumb.chat";

  private view?: vscode.WebviewView;
  /** The chat moved into an editor tab; it wins over the side bar. */
  private panel?: vscode.WebviewPanel;
  /** The conversation so far, replayed when the chat moves. */
  private transcript: ToWebview[] = [];
  private followUps: { id: number; text: string }[] = [];
  private nextFollowUp = 1;
  private creating?: Promise<void>;
  /** Bumped when the session is dropped, so a late `session/new` is discarded. */
  private generation = 0;
  private usage?: { used: number; size: number };
  private canSendImages = false;
  private sendNext = false;
  private ready = false;
  private queued: ToWebview[] = [];
  private connection?: AgentConnection;
  private starting?: Promise<AgentConnection>;
  private sessionId?: string;
  /** The folder the current session belongs to. */
  private sessionCwd?: string;
  /** Closes an open question when its turn ends. */
  private asking?: vscode.CancellationTokenSource;
  private busy = false;
  /** Sessions beside the chat's own, by id. */
  private readonly side = new Map<string, SideHandlers>();
  /** Whether a side session holds the agent; `crumb acp` runs one turn at a time. */
  private sideBusy = false;
  readonly approvals = new Approvals({
    post: (message) => this.post(message),
    visible: () => this.visible,
    show: () => void this.reveal(),
  });
  /** Selections and files attached to the next prompt. */
  readonly attachments = new ContextStore();
  private readonly pickers = new SessionPickers();
  private readonly folders: FolderChoice;
  private readonly commandLists = new CommandLists();
  /** `agentCapabilities._meta` of the running crumb. */
  private agentMeta: Record<string, unknown> = {};
  private readonly sessionChanged = new vscode.EventEmitter<void>();
  /** Fires when the session starts, ends a turn, or goes away. */
  readonly onDidChangeSession = this.sessionChanged.event;
  private readonly agentChanged = new vscode.EventEmitter<AgentStarted | undefined>();
  private readonly agentNotified = new vscode.EventEmitter<{ method: string; params: unknown }>();
  /** Fires when `crumb acp` has started (with its initialize result) and when it goes away. */
  readonly onDidChangeAgent = this.agentChanged.event;
  /** Crumb's `_`-prefixed notifications. */
  readonly onAgentNotification = this.agentNotified.event;

  constructor(
    private readonly context: vscode.ExtensionContext,
    private readonly log: vscode.OutputChannel,
  ) {
    this.folders = new FolderChoice(context.workspaceState);
    this.attachments.onDidChange(() => this.post({ type: "context", items: this.attachments.chips() }));
    context.subscriptions.push(
      vscode.workspace.onDidChangeWorkspaceFolders(() => {
        if (this.connection && !this.connection.isClosed) {
          void this.sendHistory();
        }
      }),
    );
  }

  openHistory(): void {
    void this.show().then(() => this.post({ type: "openHistory" }));
  }

  private async sendHistory(): Promise<void> {
    try {
      const agent = await this.agent();
      const folders = await loadHistory(agent, this.agentMeta, this.sessionId);
      this.post({ type: "history", folders, canEdit: canEditHistory(this.agentMeta) });
    } catch (error) {
      this.notice(withHint(describe(error)), "error");
    }
  }

  private async history(message: Extract<FromWebview, { type: "history" }>): Promise<void> {
    const { action, folder, id, title } = message;
    if (action === "list") {
      await this.sendHistory();
      return;
    }
    // The webview may only name a folder that is open in this window.
    if (!id || !workspacePaths().some((candidate) => candidate.path === folder) || !folder) {
      return;
    }
    if (action === "open") {
      await this.openSessionById(id, folder);
      return;
    }
    try {
      const agent = await this.agent();
      if (action === "rename") {
        const name = await vscode.window.showInputBox({ title: "Rename session", value: title });
        if (!name?.trim()) {
          return;
        }
        await agent.extension("_crumb/session/rename", { cwd: folder, sessionId: id, title: name.trim() });
      } else {
        const archived = action === "archive";
        await agent.extension("_crumb/session/archive", { cwd: folder, sessionId: id, archived });
      }
    } catch (error) {
      this.notice(describe(error), "error");
    }
    await this.sendHistory();
  }

  /** What the customizations page shows about this setup. */
  configuration(): ConfigRow[] {
    const session = this.pickers.view().map((view) => ({
      group: "Current session",
      name: view.name,
      value: view.choices.find((choice) => choice.value === view.value)?.name ?? view.value,
      setting: view.id,
    }));
    const usage = this.usage
      ? `${this.usage.used.toLocaleString()} of ${this.usage.size.toLocaleString()} tokens`
      : "Not measured yet";
    const settings = vscode.workspace.getConfiguration("crumb");
    return [
      ...session,
      { group: "Current session", name: "Context used", value: usage },
      { group: "Extension", name: "Crumb executable", value: crumbCommand() },
      { group: "Extension", name: "Open on startup", value: settings.get<boolean>("openOnStartup") ? "On" : "Off" },
      { group: "Extension", name: "Workspace folder", value: this.root },
    ];
  }

  changeSetting(id: string): Promise<void> {
    return this.choose(id, "");
  }

  /** Shows the view and puts the cursor in the message box. */
  async reveal(): Promise<void> {
    await this.show();
    this.post({ type: "focusInput" });
  }

  private async show(): Promise<void> {
    if (this.panel) {
      this.panel.reveal();
    } else {
      await vscode.commands.executeCommand(`${ChatViewProvider.viewType}.focus`);
    }
  }

  /** Moves the chat into an editor tab, and into its own window if asked. */
  async openInEditor(newWindow = false): Promise<void> {
    if (!this.panel) {
      const media = vscode.Uri.joinPath(this.context.extensionUri, "media");
      const panel = vscode.window.createWebviewPanel(PANEL_TYPE, "Crumb", vscode.ViewColumn.Active, {
        enableScripts: true,
        localResourceRoots: [media],
        retainContextWhenHidden: true,
      });
      panel.iconPath = vscode.Uri.joinPath(media, "icon.png");
      this.panel = panel;
      if (this.view) {
        this.view.webview.html = IN_EDITOR;
      }
      this.attach(panel.webview);
      panel.onDidDispose(() => {
        this.panel = undefined;
        this.ready = false;
        this.approvals.cancelAll(CHAT_GROUP);
        if (this.view) {
          this.attach(this.view.webview);
        }
      });
    }
    this.panel.reveal();
    if (newWindow) {
      await vscode.commands.executeCommand("workbench.action.moveEditorToNewWindow");
    }
  }

  openPanel(name: "running" | "memory"): void {
    void this.show().then(() => this.post({ type: "openPanel", name }));
  }

  /** Sends `text` as a prompt, or queues it while a turn runs. */
  send(text: string): void {
    void this.reveal();
    if (this.busy) {
      this.enqueue(text);
    } else {
      void this.prompt(text);
    }
  }

  /**
   * Starts a session of its own on the chat's `crumb acp`, for a turn the
   * chat does not show. Crumb runs one turn at a time per process, so this
   * fails while the chat is answering, and the chat waits for `end`. It runs
   * in the workspace folder that holds `file`, when one does.
   */
  async beginSideSession(handlers: SideHandlers, file?: vscode.Uri): Promise<SideSession> {
    if (this.busy) {
      throw new Error("Crumb is answering in the chat. Wait for it or stop it, then ask again.");
    }
    if (this.sideBusy) {
      throw new Error("Crumb is already working on an inline ask.");
    }
    this.sideBusy = true;
    try {
      const connection = await this.agent();
      // The caller limits which files may change, so it must see every edit.
      if (this.agentMeta[ASK_EVERY_TIME] !== true) {
        throw new Error("Update Crumb to use inline ask: this version cannot keep edits to the selected file.");
      }
      const cwd = (file && folderOf(file)) ?? this.folders.current();
      const { sessionId } = await connection.newSession(cwd, { [ASK_EVERY_TIME]: true });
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
    const media = vscode.Uri.joinPath(this.context.extensionUri, "media");
    view.webview.options = { enableScripts: true, localResourceRoots: [media] };
    view.onDidDispose(() => {
      this.view = undefined;
      if (!this.panel) {
        this.ready = false;
        this.approvals.cancelAll(CHAT_GROUP);
      }
    });
    if (this.panel) {
      view.webview.html = IN_EDITOR;
    } else {
      this.attach(view.webview);
    }
  }

  private attach(webview: vscode.Webview): void {
    this.ready = false;
    this.queued = [];
    webview.html = this.html(webview, vscode.Uri.joinPath(this.context.extensionUri, "media"));
    webview.onDidReceiveMessage((message: FromWebview) => this.receive(message));
  }

  private get webview(): vscode.Webview | undefined {
    return this.panel?.webview ?? this.view?.webview;
  }

  /** Shows the sign-in screen until crumb has an account, then opens a session. */
  async checkAuth(detail?: string): Promise<void> {
    let state = await authState(crumbCommand());
    if (state === "signedOut" && this.context.globalState.get(SKIP_SIGN_IN)) {
      state = "ok";
    }
    this.post({ type: "auth", state, detail });
    if (state === "ok") {
      await this.ensureSession();
    }
  }

  private async signInWith(action: Extract<FromWebview, { type: "auth" }>["action"]): Promise<void> {
    switch (action) {
      case "browser":
        try {
          this.post({ type: "auth", state: "checking" });
          await (await this.agent()).authenticate("crumb-browser");
          await this.checkAuth();
        } catch (error) {
          await this.checkAuth(describe(error));
        }
        break;
      case "terminal":
        this.signIn();
        break;
      case "skip":
        await this.context.globalState.update(SKIP_SIGN_IN, true);
        await this.checkAuth();
        break;
      case "check":
        await this.checkAuth();
        break;
      case "install":
        await vscode.env.openExternal(vscode.Uri.parse("https://crumb.elixpo.com/docs/getting-started"));
        break;
      case "path":
        await vscode.commands.executeCommand("workbench.action.openSettings", "crumb.path");
        break;
    }
  }

  /** Opens a session ahead of the first message, so its pickers show. */
  private ensureSession(): Promise<void> {
    if (this.sessionId || this.busy) {
      return Promise.resolve();
    }
    this.creating ??= this.createSession()
      .catch((error: unknown) => this.post({ type: "notice", level: "error", text: withHint(describe(error)) }))
      .finally(() => (this.creating = undefined));
    return this.creating;
  }

  private async createSession(cwd = this.folders.current()): Promise<void> {
    const generation = this.generation;
    const agent = await this.agent();
    const created = await agent.newSession(cwd);
    if (generation !== this.generation || this.sessionId) {
      await agent.closeSession(created.sessionId);
      return;
    }
    this.sessionId = created.sessionId;
    this.sessionCwd = cwd;
    this.resetPickers(created);
    this.post({ type: "plan", entries: [] });
    this.postCommands();
    this.sessionChanged.fire();
  }

  private postCommands(): void {
    const custom = (this.sessionId ? this.commandLists.get(this.sessionId) : undefined) ?? [];
    const names = new Set(custom.map((command) => command.name));
    const builtIn = [
      ...Object.entries(ACTIONS),
      ...Object.entries(PROMPTS).map(([name, template]) => [name, template.description]),
    ]
      .filter(([name]) => !names.has(name))
      .map(([name, description]) => ({ name, description }));
    this.post({ type: "commands", commands: [...custom, ...builtIn] });
  }

  /**
   * Handles a `/` command: true when it ran here, or the request to send
   * instead; false for any other text.
   */
  private slash(text: string): boolean | string {
    const parsed = parseSlash(text);
    const custom = this.sessionId ? this.commandLists.get(this.sessionId) : undefined;
    if (!parsed || custom?.some((command) => command.name === parsed.name)) {
      return false;
    }
    const { name, args } = parsed;
    if (Object.hasOwn(PROMPTS, name)) {
      if (PROMPTS[name].selection && this.attachments.isEmpty) {
        const selection = selectionItem(activeEditor());
        if (typeof selection !== "string") {
          this.attachments.add(selection);
        }
      }
      return expandPrompt(name, args);
    }
    if (!Object.hasOwn(ACTIONS, name)) {
      return false;
    }
    const run = (command: string, ...rest: unknown[]) => vscode.commands.executeCommand(command, ...rest);
    const commands: Record<string, () => unknown> = {
      new: () => this.newSession(),
      clear: () => this.newSession(),
      resume: () => this.openHistory(),
      compact: () => this.compact(args),
      context: () => this.showContext(),
      status: () => this.showStatus(),
      model: () => this.choose("model", args),
      effort: () => this.choose("effort", args),
      mode: () => this.choose("mode", args),
      plan: () => this.choose("mode", "plan"),
      permissions: () => this.choose("permissions", args),
      tools: () => this.choose("tools", args),
      agents: () => this.openPanel("running"),
      tasks: () => this.showTasks(),
      memory: () => this.openPanel("memory"),
      mcp: () => this.attachResource(),
      screenshot: () => this.attachScreenshot(),
      customize: () => run("crumb.openCustomizations"),
      skills: () => run("crumb.openCustomizations"),
      hooks: () => run("crumb.openCustomizations"),
      plugins: () => run("crumb.openCustomizations"),
      rewind: () => run("crumb.checkpoints.focus"),
      undo: () => run("crumb.undoLastEdit"),
      redo: () => run("crumb.redoLastEdit"),
      copy: () => this.copyAnswer(),
      export: () => this.exportChat(),
      settings: () => run("crumb.openSettings"),
      config: () => run("crumb.openSettings"),
      login: () => this.signIn(),
      logout: () => this.inTerminal("/auth logout"),
      doctor: () => this.inTerminal("/doctor"),
      cost: () => this.inTerminal("/cost"),
      terminal: () => this.continueInTerminal(),
      help: () => this.showHelp(),
    };
    void commands[name]?.();
    return true;
  }

  private notice(text: string, level: "info" | "error" = "info"): void {
    this.post({ type: "notice", level, text });
  }

  /** Picks a setting by name, or from a list when none is given. */
  private async choose(id: string, wanted: string): Promise<void> {
    await this.ensureSession();
    const view = this.pickers.view().find((candidate) => candidate.id === id);
    if (!view) {
      this.notice(`This session offers no ${id} setting.`);
      return;
    }
    const lower = wanted.toLowerCase();
    let value = view.choices.find(
      (choice) => choice.value.toLowerCase() === lower || choice.name.toLowerCase() === lower,
    )?.value;
    if (value === undefined) {
      const picked = await vscode.window.showQuickPick(
        view.choices.map((choice) => ({
          label: choice.name,
          description: choice.value === view.value ? "current" : undefined,
          detail: choice.description,
          value: choice.value,
        })),
        { placeHolder: view.name },
      );
      value = picked?.value;
    }
    if (value !== undefined) {
      await this.pick(id, value);
    }
  }

  private showContext(): void {
    this.notice(
      this.usage
        ? `Context: ${this.usage.used.toLocaleString()} of ${this.usage.size.toLocaleString()} tokens (estimated).`
        : "Context use is not known yet. Send a message first.",
    );
  }

  private showStatus(): void {
    const settings = this.pickers.view().map((view) => {
      const current = view.choices.find((choice) => choice.value === view.value);
      return `${view.name}: ${current?.name ?? view.value}`;
    });
    this.notice([`Session: ${this.sessionId ?? "not started"}`, `Folder: ${this.root}`, ...settings].join("\n"));
  }

  private showHelp(): void {
    const lines = [
      ...Object.entries(ACTIONS),
      ...Object.entries(PROMPTS).map(([name, template]) => [name, template.description]),
    ].map(([name, description]) => `/${name}  ${description}`);
    this.notice(lines.join("\n"));
  }

  private async compact(focus: string): Promise<void> {
    if (this.agentMeta["com.elixpo.crumb/compact"] !== true) {
      this.notice("Update Crumb to compact from the chat.");
      return;
    }
    if (!this.sessionId || !this.connection || this.busy) {
      this.notice("There is nothing to compact yet.");
      return;
    }
    this.setBusy(true);
    try {
      const result = (await this.connection.extension("_crumb/compact", { sessionId: this.sessionId, focus })) as {
        message?: string;
      };
      this.notice(result.message ?? "Compacted.");
    } catch (error) {
      this.notice(describe(error), "error");
    } finally {
      this.setBusy(false);
      this.sendQueued();
    }
  }

  private async attachResource(): Promise<void> {
    await this.ensureSession();
    const connection = this.connection;
    const sessionId = this.sessionId;
    if (!connection || !sessionId || this.busy || this.agentMeta["com.elixpo.crumb/mcp-resources"] !== true) {
      this.notice("MCP resources need an idle session and an up-to-date Crumb.");
      return;
    }
    await this.attachFrom(() => mcpResources(connection, sessionId));
  }

  private attachScreenshot(): Promise<void> {
    if (!this.canSendImages) {
      this.notice("The configured model does not take images.");
      return Promise.resolve();
    }
    return this.attachFrom(screenshot);
  }

  /** The newest answer's text. */
  private lastAnswer(): string {
    let answer = "";
    for (const message of this.transcript) {
      if (message.type === "user") {
        answer = "";
      } else if (message.type === "chunk" && message.kind === "message") {
        answer += message.text;
      }
    }
    return answer;
  }

  private async copyAnswer(): Promise<void> {
    const answer = this.lastAnswer();
    if (!answer) {
      this.notice("There is no answer to copy yet.");
      return;
    }
    await vscode.env.clipboard.writeText(answer);
    this.notice("Copied the last answer.");
  }

  private async exportChat(): Promise<void> {
    let content = "";
    let previous = "";
    for (const message of this.transcript) {
      if (message.type === "user") {
        content += `\n\n## You\n\n${message.text}`;
        previous = "user";
      } else if (message.type === "chunk" && message.kind === "message") {
        content += previous === "message" ? message.text : `\n\n## Crumb\n\n${message.text}`;
        previous = "message";
      } else if (message.type === "tool" && message.title) {
        content += `\n\n- ${message.title}`;
        previous = "tool";
      }
    }
    const document = await vscode.workspace.openTextDocument({ language: "markdown", content: content.trim() });
    await vscode.window.showTextDocument(document);
  }

  /** Types a terminal-only command into a new Crumb terminal. */
  private inTerminal(command: string): void {
    const terminal = vscode.window.createTerminal({ name: "Crumb", cwd: this.root, shellPath: crumbCommand() });
    terminal.show();
    terminal.sendText(command);
  }

  private async ask(params: unknown): Promise<unknown> {
    const request = params as QuestionRequest;
    if (request.sessionId !== this.sessionId) {
      return undefined;
    }
    await this.show();
    const source = new vscode.CancellationTokenSource();
    this.asking = source;
    try {
      return await askQuestion(request, source.token);
    } finally {
      source.dispose();
      if (this.asking === source) {
        this.asking = undefined;
      }
    }
  }

  private enqueue(text: string): void {
    this.followUps.push({ id: this.nextFollowUp++, text });
    this.showQueue();
  }

  private showQueue(): void {
    this.post({ type: "queue", items: this.followUps });
  }

  /** A message sent while a turn runs. */
  private async followUp(raw: string, how: "steer" | "queue" | "now"): Promise<void> {
    const text = raw.trim();
    if (!text) {
      return;
    }
    if (!this.busy) {
      await this.prompt(text);
      return;
    }
    if (how === "steer" && this.sessionId && this.connection && this.attachments.isEmpty) {
      try {
        await this.connection.extension("_crumb/steer", { sessionId: this.sessionId, text });
        this.post({ type: "user", text });
        return;
      } catch (error) {
        // An older crumb, or a command or file reference: it waits its turn.
        this.log.appendLine(`Queued instead of steering: ${describe(error)}`);
      }
    }
    if (how === "now") {
      this.followUps.unshift({ id: this.nextFollowUp++, text });
      this.showQueue();
      this.sendNext = true;
      this.cancel();
    } else {
      this.enqueue(text);
    }
  }

  private queueAction(action: "now" | "remove", id: number): void {
    const item = this.followUps.find((candidate) => candidate.id === id);
    if (!item) {
      return;
    }
    this.followUps = this.followUps.filter((candidate) => candidate !== item);
    if (action === "now") {
      this.followUps.unshift(item);
      if (this.busy) {
        this.sendNext = true;
        this.cancel();
      } else {
        this.sendQueued();
      }
    }
    this.showQueue();
  }

  private sendQueued(): void {
    const next = this.followUps.shift();
    if (next) {
      this.showQueue();
      void this.prompt(next.text);
    }
  }

  private async attachMore(): Promise<void> {
    const connection = this.connection;
    const sessionId = this.sessionId;
    const mcp =
      connection && sessionId && !this.busy && this.agentMeta["com.elixpo.crumb/mcp-resources"] === true
        ? () => mcpResources(connection, sessionId)
        : undefined;
    await this.attachFrom(() =>
      attachMenu(this.sessionCwd ?? this.folders.current(), () => void this.resumeSession(), mcp),
    );
  }

  private async attachFrom(source: () => Promise<import("./attach").NewItem[] | string>): Promise<void> {
    try {
      const items = await source();
      if (typeof items === "string") {
        void vscode.window.showWarningMessage(items);
      } else {
        items.forEach((item) => this.attachments.add(item));
      }
    } catch (error) {
      void vscode.window.showWarningMessage(describe(error));
    }
    await this.reveal();
  }

  private pasteImage(data: string, mimeType: string): void {
    if (!/^image\/(png|jpeg|gif|webp)$/.test(mimeType) || data.length > MAX_IMAGE_BASE64) {
      void vscode.window.showWarningMessage("Crumb attaches PNG, JPEG, GIF and WebP images up to 10 MB.");
      return;
    }
    const label = `pasted image ${this.nextFollowUp++}`;
    const uri = vscode.Uri.from({ scheme: "crumb-context", path: `/${label}` });
    this.attachments.add({ kind: "image", uri, label, detail: mimeType, text: data, mimeType });
  }

  private async showRunning(connection: AgentConnection): Promise<void> {
    if (!runningMethods(this.agentMeta)) {
      return;
    }
    try {
      this.postRunning(await connection.extension(RUNNING, {}));
    } catch (error) {
      this.log.appendLine(describe(error));
    }
  }

  private postRunning(value: unknown): void {
    const items = parseSnapshot(value).items.map((item) => ({
      id: item.id,
      name: item.name,
      kind: item.kind,
      status: item.status,
      activity: item.approval ? `Waiting for approval: ${item.approval}` : item.activity,
      meta: describeItem({ ...item, activity: "", approval: undefined }),
      active: isActive(item.status),
    }));
    this.post({ type: "running", items });
  }

  private async stopItem(id: string): Promise<void> {
    try {
      await this.connection?.extension(STOP, { id });
    } catch (error) {
      this.post({ type: "notice", level: "error", text: describe(error) });
    }
  }

  private async memory(action?: "accept" | "reject" | "forget", id?: string): Promise<void> {
    await this.ensureSession();
    const sessionId = this.sessionId;
    const connection = this.connection;
    if (!sessionId || !connection) {
      return;
    }
    try {
      if (action === "forget") {
        const picked = await vscode.window.showWarningMessage("Forget this memory?", { modal: true }, "Forget");
        if (picked !== "Forget") {
          return;
        }
      }
      if (action) {
        await connection.extension(`_crumb/memory/${action}`, { sessionId, id });
      }
      const listed = (await connection.extension("_crumb/memory/list", { sessionId })) as {
        proposals?: unknown[];
        entries?: unknown[];
      };
      this.post({ type: "memory", proposals: listed.proposals ?? [], entries: listed.entries ?? [] });
    } catch (error) {
      this.post({ type: "notice", level: "error", text: describe(error) });
    }
  }

  newSession(): void {
    if (this.busy) {
      this.cancel();
      this.post({ type: "notice", level: "info", text: "Stopping the current turn. Start a new session once it ends." });
      return;
    }
    const previous = this.sessionId;
    this.generation++;
    this.sessionId = undefined;
    this.approvals.reset();
    this.sessionCwd = undefined;
    this.followUps = [];
    this.showQueue();
    this.post({ type: "reset" });
    this.resetPickers();
    this.sessionChanged.fire();
    if (previous && this.connection && !this.connection.isClosed) {
      this.connection.closeSession(previous).catch((error: unknown) => this.log.appendLine(describe(error)));
    }
    // A session still being opened is dropped first, then a new one is made.
    void Promise.resolve(this.creating).then(() => this.ensureSession());
  }

  /** Continues an earlier session, showing its conversation when Crumb can replay it. */
  async resumeSession(): Promise<void> {
    if (this.busy) {
      void vscode.window.showInformationMessage("Crumb is running a turn. Stop it or wait for it to end first.");
      return;
    }
    const cwd = await this.folders.choose();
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
    void this.show();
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
      this.approvals.reset();
      this.post({ type: "reset" });
      this.resetPickers();
      this.setBusy(true);
      if (previous && previous !== sessionId) {
        await agent.closeSession(previous).catch((error: unknown) => this.log.appendLine(describe(error)));
      }
      const opened = await openSession(agent, sessionId, cwd);
      // The resumed session's own mode, model and effort, and its checkpoints.
      this.resetPickers(opened.setup);
      this.sessionChanged.fire();
      if (!opened.replayed) {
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

  /** The folder new work happens in. */
  get root(): string {
    return this.sessionCwd ?? this.folders.current();
  }

  /** Whether the chat is on screen. */
  get visible(): boolean {
    return this.panel?.visible ?? this.view?.visible ?? false;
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
    const cwd = this.sessionCwd ?? this.folders.current();
    this.sessionId = undefined;
    this.sessionCwd = undefined;
    this.approvals.reset();
    this.post({ type: "reset" });
    this.resetPickers();
    this.sessionChanged.fire();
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
    this.asking?.cancel();
    // Crumb drops its waiting approvals on cancel; close their cards too.
    this.approvals.cancelAll(CHAT_GROUP);
    if (this.busy && this.sessionId && this.connection && !this.connection.isClosed) {
      this.connection.cancel(this.sessionId);
    }
  }

  /** Crumb: Select Workspace Folder. A session in another folder is closed. */
  async selectFolder(): Promise<void> {
    if (this.busy) {
      void vscode.window.showInformationMessage("Crumb is running a turn. Stop it or wait for it to end first.");
      return;
    }
    const picked = await this.folders.pick();
    if (picked && this.sessionId && picked !== this.sessionCwd && !this.busy) {
      this.newSession();
    }
  }

  /** Shows the chat with its task list open. */
  showTasks(): void {
    void this.show().then(() => this.post({ type: "showPlan" }));
  }

  signIn(): void {
    const terminal = vscode.window.createTerminal({
      name: "Crumb sign-in",
      shellPath: crumbCommand(),
      shellArgs: ["auth", "login"],
    });
    terminal.show();
    const closed = vscode.window.onDidCloseTerminal((candidate) => {
      if (candidate === terminal) {
        closed.dispose();
        void this.checkAuth();
      }
    });
  }

  /** Crumb: Cycle Mode, and Shift+Tab in the message box. */
  cycleMode(): void {
    const next = this.pickers.nextMode();
    if (next) {
      void this.pick(next.id, next.value);
    } else if (!this.sessionId) {
      void vscode.window.showInformationMessage("Crumb offers its modes once a session starts. Send a message first.");
    }
  }

  /** Sends a picker choice to Crumb, then shows what Crumb answered. */
  private async pick(id: string, value: string): Promise<void> {
    if (value === "full-access") {
      const picked = await vscode.window.showWarningMessage(
        "Let Crumb run without asking, with the sandbox off?",
        { modal: true },
        "Allow",
      );
      if (picked !== "Allow") {
        this.showPickers();
        return;
      }
    }
    const sessionId = this.sessionId;
    const connection = this.connection;
    if (sessionId && connection && !connection.isClosed) {
      try {
        await this.pickers.choose(connection, sessionId, id, value);
      } catch (error) {
        this.post({ type: "notice", level: "error", text: describe(error) });
      }
    }
    if (sessionId === this.sessionId) {
      this.showPickers();
    }
  }

  /** Takes a new session's pickers, or clears them without one. */
  private resetPickers(setup?: SessionSetup): void {
    this.pickers.reset(setup);
    this.showPickers();
  }

  private showPickers(): void {
    this.post({ type: "pickers", pickers: this.pickers.view() });
  }

  /** Starts `crumb acp` if it is not running. */
  connect(): Promise<AgentConnection> {
    return this.agent();
  }

  dispose(): void {
    this.approvals.dispose();
    this.attachments.dispose();
    this.connection?.dispose();
    this.connection = undefined;
    this.sessionChanged.dispose();
    this.agentChanged.dispose();
    this.agentNotified.dispose();
  }

  currentSession(): CurrentSession | undefined {
    if (!this.connection || this.connection.isClosed || !this.sessionId) {
      return undefined;
    }
    return { agent: this.connection, sessionId: this.sessionId, meta: this.agentMeta, busy: this.busy };
  }

  private receive(message: FromWebview): void {
    switch (message.type) {
      case "ready":
        this.ready = true;
        void this.webview?.postMessage({ type: "welcome", firstTime: !this.context.globalState.get(WELCOMED) });
        void this.context.globalState.update(WELCOMED, true);
        for (const past of [...this.transcript, ...this.queued.splice(0).filter((late) => !this.transcript.includes(late))]) {
          void this.webview?.postMessage(past);
        }
        this.post({ type: "busy", busy: this.busy });
        this.post({ type: "context", items: this.attachments.chips() });
        this.showPickers();
        this.showQueue();
        if (this.usage) {
          this.post({ type: "usage", ...this.usage });
        }
        if (this.sessionId) {
          this.postCommands();
        } else {
          this.post({ type: "auth", state: "checking" });
          void this.checkAuth();
        }
        break;
      case "prompt":
        void this.prompt(message.text);
        break;
      case "history":
        void this.history(message);
        break;
      case "followUp":
        void this.followUp(message.text, message.how);
        break;
      case "queue":
        this.queueAction(message.action, message.id);
        break;
      case "attach":
        void this.attachMore();
        break;
      case "image":
        if (this.canSendImages) {
          this.pasteImage(message.data, message.mimeType);
        } else {
          void vscode.window.showWarningMessage("The configured model does not take images.");
        }
        break;
      case "auth":
        void this.signInWith(message.action);
        break;
      case "panel":
        if (message.name === "memory") {
          void this.memory();
        } else if (this.connection) {
          void this.showRunning(this.connection);
        }
        break;
      case "stopItem":
        void this.stopItem(message.id);
        break;
      case "memory":
        void this.memory(message.action, message.id);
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
      case "pickContext":
        void this.pickContext();
        break;
      case "removeContext":
        this.attachments.remove(String(message.id));
        break;
      case "openFile": {
        const target = linkTarget(message);
        if (target) {
          openLink(target, this.sessionCwd ?? this.folders.current()).catch((error: unknown) => this.log.appendLine(describe(error)));
        }
        break;
      }
      case "pick":
        void this.pick(message.id, message.value);
        break;
      case "cycleMode":
        this.cycleMode();
        break;
    }
  }

  private post(message: ToWebview): void {
    this.record(message);
    if (this.webview && this.ready) {
      void this.webview.postMessage(message);
    } else if (this.queued.length < MAX_QUEUED) {
      this.queued.push(message);
    }
  }

  private record(message: ToWebview): void {
    if (message.type === "reset") {
      this.transcript = [];
      this.usage = undefined;
    } else if (["user", "chunk", "tool", "turnEnd", "notice", "plan"].includes(message.type)) {
      this.transcript.push(message);
      if (this.transcript.length > MAX_QUEUED) {
        this.transcript.shift();
      }
    }
  }

  private setBusy(busy: boolean): void {
    this.busy = busy;
    this.post({ type: "busy", busy });
  }

  private async pickContext(): Promise<void> {
    const item = await pickContext();
    if (typeof item === "string") {
      void vscode.window.showWarningMessage(item);
    } else if (item) {
      this.attachments.add(item);
    }
    this.post({ type: "contextPicked", picked: typeof item === "object" });
    await this.reveal();
  }

  private async prompt(raw: string): Promise<void> {
    const typed = raw.trim();
    const command = this.slash(typed);
    if (command === true) {
      return;
    }
    const text = command || typed;
    if (this.busy || (!text && this.attachments.isEmpty)) {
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
    let stopped = false;
    const items: ContextItem[] = this.attachments.take();
    this.post({ type: "user", text: typed, attachments: items.length ? items.map((item) => item.label) : undefined });
    let sent = false;
    try {
      const blocks = [...(text ? [{ type: "text" as const, text }] : []), ...(await contextBlocks(items))];
      const chosen = this.sessionId ? undefined : await this.folders.choose();
      await this.creating;
      const agent = await this.agent();
      if (!this.sessionId) {
        await this.createSession(chosen);
      }
      if (!this.sessionId) {
        throw new Error("No session could be opened. Send the message again.");
      }
      sent = true;
      const stopReason = await agent.prompt(this.sessionId, blocks);
      stopped = stopReason === "cancelled";
      this.post({ type: "turnEnd", stopReason });
      announceTurnEnd(this.view?.visible === true, stopReason);
    } catch (error) {
      if (!sent) {
        this.attachments.restore(items);
      }
      this.post({ type: "notice", level: "error", text: withHint(describe(error)) });
      announceTurnEnd(this.view?.visible === true, describe(error), true);
    } finally {
      this.asking?.cancel();
      this.approvals.cancelAll(CHAT_GROUP);
      this.setBusy(false);
      this.sessionChanged.fire();
      // Stop holds the queue; "send now" stops in order to send.
      if (this.sendNext || (sent && !stopped)) {
        this.sendNext = false;
        this.sendQueued();
      }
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
    const connection: AgentConnection = new AgentConnection(command, this.folders.current(), {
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
      ask: (params) => this.ask(params),
      log: (line) => this.log.appendLine(line),
      exited: (reason) => this.exited(connection, reason),
      extensionNotification: (method, params) => {
        if (method === CHANGED) {
          this.postRunning(params);
        }
        this.agentNotified.fire({ method, params });
      },
    });
    this.connection = connection;
    try {
      const version = String(this.context.extension.packageJSON.version ?? "0.0.0");
      const info = await connection.initialize(version);
      this.agentMeta = info.agentCapabilities?._meta ?? {};
      this.canSendImages =
        (info.agentCapabilities as { promptCapabilities?: { image?: boolean } } | undefined)?.promptCapabilities?.image === true;
      void this.showRunning(connection);
      this.log.appendLine(`Connected to ${info.agentInfo?.title ?? "Crumb"} ${info.agentInfo?.version ?? ""}`.trim());
      this.agentChanged.fire({ connection, info });
      return connection;
    } catch (error) {
      connection.dispose();
      if (connection.notFound) {
        void offerInstall();
      }
      throw error;
    }
  }

  private exited(connection: AgentConnection, reason: string): void {
    this.log.appendLine(reason);
    if (connection !== this.connection) {
      return;
    }
    this.connection = undefined;
    this.generation++;
    this.sessionId = undefined;
    this.post({ type: "running", items: [] });
    this.approvals.cancelAll();
    this.resetPickers();
    this.commandLists.clear();
    this.post({ type: "commands", commands: [] });
    this.sessionChanged.fire();
    this.agentChanged.fire(undefined);
    this.sessionCwd = undefined;
    // A failed start is reported by the prompt that tried it.
    if (this.busy) {
      return;
    }
    this.post({ type: "notice", level: "error", text: `${reason} Send a message to start it again.` });
  }

  private update(sessionId: string, update: SessionUpdate): void {
    if (update.sessionUpdate === "available_commands_update") {
      // This can arrive before session/new answers, so keep it by session.
      const commands = slashCommands(update);
      this.commandLists.set(sessionId, commands);
      if (sessionId === this.sessionId) {
        this.postCommands();
      }
      return;
    }
    if (update.sessionUpdate === "usage_update") {
      const { used, size } = update as unknown as { used?: unknown; size?: unknown };
      if (typeof used === "number" && typeof size === "number") {
        this.usage = { used, size };
        this.post({ type: "usage", used, size });
      }
      return;
    }
    if (sessionId !== this.sessionId) {
      return;
    }
    if (this.pickers.apply(update)) {
      this.showPickers();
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
          diffs: content && toolDiffs(content),
        });
        this.approvals.toolUpdate(update);
        break;
      }
      case "plan":
        this.post({ type: "plan", entries: planEntries(update) });
        break;
      default:
        break;
    }
  }

  private html(webview: vscode.Webview, media: vscode.Uri): string {
    const nonce = makeNonce();
    const uri = (file: string) => webview.asWebviewUri(vscode.Uri.joinPath(media, file)).toString();
    const styles = ["chat.css", "approvals.css", "plan.css", "ui.css", "theme.css"]
      .map((file) => `<link rel="stylesheet" href="${uri(file)}">`)
      .join("\n");
    const scripts = ["icons.js", "links.js", "markdown.js", "highlight.js", "pickers.js", "chat.js", "approvals.js", "plan.js", "commands.js", "panels.js", "history.js"]
      .map((file) => `<script nonce="${nonce}" src="${uri(file)}"></script>`)
      .join("\n");
    const csp = [
      "default-src 'none'",
      `style-src ${webview.cspSource}`,
      `img-src ${webview.cspSource} data:`,
      `script-src 'nonce-${nonce}'`,
    ].join("; ");
    const icon = (paths: string) =>
      `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" aria-hidden="true">${paths}</svg>`;
    return `<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="UTF-8">
<meta http-equiv="Content-Security-Policy" content="${csp}">
<meta name="viewport" content="width=device-width, initial-scale=1.0">
${styles}
<title>Crumb</title>
</head>
<body data-panda="${uri("icon.png")}">
<main id="log" aria-live="polite"></main>
<form id="composer">
<textarea id="input" rows="3" placeholder="Ask Crumb anything, @ for files, / for commands" aria-label="Message"></textarea>
<div class="actions">
<button type="button" class="icon" id="attach" title="Add context" aria-label="Add context">${icon('<path d="M8 3v10M3 8h10"/>')}</button>
<button type="button" class="icon" id="slash" title="Commands" aria-label="Commands">${icon('<path d="M10.5 3 5.500 13"/>')}</button>
<div id="pickers" hidden></div>
<span class="spacer"></span>
<span id="usage" hidden><svg viewBox="0 0 36 36" aria-hidden="true"><circle cx="18" cy="18" r="15.9"/><circle class="ring-fill" cx="18" cy="18" r="15.9" pathLength="100"/></svg><span></span></span>
<button type="button" class="icon" id="stop" title="Stop (Esc)" aria-label="Stop" hidden>${icon('<rect x="5" y="5" width="6" height="6" fill="currentColor"/>')}</button>
<button type="submit" class="icon" id="send" title="Send (Enter)" aria-label="Send">${icon('<path d="M13 3v5H4M7 5 4 8l3 3"/>')}</button>
<button type="button" class="icon" id="sendMore" title="Send options" aria-label="Send options" hidden>${icon('<path d="m4 6 4 4 4-4"/>')}</button>
</div>
</form>
${scripts}
</body>
</html>`;
  }
}

function toolDiffs(content: ToolCallContent[]): { path: string; oldText?: string; newText: string }[] | undefined {
  const diffs = content.flatMap((block) => {
    const { type, path, oldText, newText } = block as { type: string; path?: string; oldText?: string; newText?: string };
    const fits = (oldText?.length ?? 0) + (newText?.length ?? 0) <= MAX_TOOL_OUTPUT * 5;
    return type === "diff" && path && typeof newText === "string" && fits ? [{ path, oldText, newText }] : [];
  });
  return diffs.length ? diffs : undefined;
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
async function offerInstall(): Promise<void> {
  const install = "Install Instructions";
  const settings = "Set Path";
  const choice = await vscode.window.showErrorMessage("Crumb was not found on this machine.", install, settings);
  if (choice === install) {
    await vscode.env.openExternal(vscode.Uri.parse("https://crumb.elixpo.com/docs/getting-started"));
  } else if (choice === settings) {
    await vscode.commands.executeCommand("workbench.action.openSettings", "crumb.path");
  }
}

export function crumbCommand(): string {
  const configured = vscode.workspace.getConfiguration("crumb").get<string>("path", "").trim();
  if (!configured) {
    return "crumb";
  }
  return configured.replace(/^~(?=$|[\\/])/, os.homedir());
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
  return randomBytes(24).toString("base64url");
}
