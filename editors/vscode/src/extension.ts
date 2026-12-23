import * as vscode from "vscode";
import { ChatViewProvider } from "./chatView";
import { InlineAsk } from "./inlineAsk";

export function activate(context: vscode.ExtensionContext): void {
  const log = vscode.window.createOutputChannel("Crumb");
  const chat = new ChatViewProvider(context, log);
  const inlineAsk = new InlineAsk(chat);
  context.subscriptions.push(
    log,
    inlineAsk,
    chat,
    vscode.window.registerWebviewViewProvider(ChatViewProvider.viewType, chat, {
      webviewOptions: { retainContextWhenHidden: true },
    }),
    vscode.commands.registerCommand("crumb.newSession", () => chat.newSession()),
    vscode.commands.registerCommand("crumb.cancel", () => chat.cancel()),
    vscode.commands.registerCommand("crumb.signIn", () => chat.signIn()),
    vscode.commands.registerCommand("crumb.showLog", () => log.show()),
    vscode.commands.registerCommand("crumb.askSelection", () => inlineAsk.start()),
  );
}

export function deactivate(): void {
  // The provider is disposed with the subscriptions, which stops crumb.
}
