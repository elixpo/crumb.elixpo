import * as vscode from "vscode";
import { ChatViewProvider } from "./chatView";
import { RunningView } from "./runningView";

export function activate(context: vscode.ExtensionContext): void {
  const log = vscode.window.createOutputChannel("Crumb");
  const chat = new ChatViewProvider(context, log);
  context.subscriptions.push(
    log,
    chat,
    vscode.window.registerWebviewViewProvider(ChatViewProvider.viewType, chat, {
      webviewOptions: { retainContextWhenHidden: true },
    }),
    vscode.commands.registerCommand("crumb.newSession", () => chat.newSession()),
    vscode.commands.registerCommand("crumb.cancel", () => chat.cancel()),
    vscode.commands.registerCommand("crumb.signIn", () => chat.signIn()),
    vscode.commands.registerCommand("crumb.showLog", () => log.show()),
    new RunningView(chat, log).register(),
  );
}

export function deactivate(): void {
  // The provider is disposed with the subscriptions, which stops crumb.
}
