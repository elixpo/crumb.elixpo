// The agent's `ask_user` questions, sent by Crumb as `_crumb/ask`.

import * as vscode from "vscode";

export interface QuestionRequest {
  sessionId: string;
  prompt: string;
  kind: "single" | "multiple" | "text";
  options: { label: string; description?: string | null }[];
  allowOther: boolean;
}

export type QuestionReply = { selected: string[] } | { text: string } | undefined;

interface Item extends vscode.QuickPickItem {
  other?: boolean;
}

/** Asks the user; `undefined` when the question is dismissed. */
export async function askQuestion(request: QuestionRequest, token: vscode.CancellationToken): Promise<QuestionReply> {
  const title = "Crumb asks";
  const typed = async (): Promise<QuestionReply> => {
    const text = await vscode.window.showInputBox({ title, prompt: request.prompt, ignoreFocusOut: true }, token);
    return text?.trim() ? { text } : undefined;
  };
  if (request.kind === "text" || !request.options.length) {
    return typed();
  }
  const items: Item[] = request.options.map((option) => ({
    label: option.label,
    detail: option.description ?? undefined,
  }));
  if (request.allowOther) {
    items.push({ label: "Other…", other: true, alwaysShow: true });
  }
  const options = { title, placeHolder: request.prompt, ignoreFocusOut: true };
  if (request.kind === "multiple") {
    const picked = await vscode.window.showQuickPick(items, { ...options, canPickMany: true }, token);
    if (picked?.some((item) => item.other)) {
      return typed();
    }
    return picked?.length ? { selected: picked.map((item) => item.label) } : undefined;
  }
  const picked = await vscode.window.showQuickPick(items, options, token);
  if (!picked) {
    return undefined;
  }
  return picked.other ? typed() : { selected: [picked.label] };
}
