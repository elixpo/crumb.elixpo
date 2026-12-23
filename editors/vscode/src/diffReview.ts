// Crumb's file edits in VS Code's diff editor. Both sides are served from
// memory through a read-only content provider, so nothing is written to
// disk; Crumb itself applies an edit once it is approved.

import * as vscode from "vscode";

/** One `diff` block of a tool call. `oldText` is null for a new file. */
export interface FileDiff {
  path: string;
  oldText: string | null;
  newText: string;
}

/** Edits that already ran, opened from the chat's "View diff". */
const VIEW_SCHEME = "crumb-diff";
/** Edits waiting for approval; their diff editors offer Accept and Reject. */
export const REVIEW_SCHEME = "crumb-review";
/** Finished tool calls whose diffs stay viewable. */
const MAX_VIEWED = 50;

export class DiffReview implements vscode.Disposable {
  /** Document text by URI. */
  private readonly texts = new Map<string, string>();
  /** The URIs opened for each approval or tool call. */
  private readonly owned = new Map<string, Set<string>>();
  private readonly viewers: string[] = [];
  private readonly registrations: vscode.Disposable[];
  private generation = 0;

  constructor() {
    const provider: vscode.TextDocumentContentProvider = {
      provideTextDocumentContent: (uri) => this.texts.get(uri.toString()) ?? "",
    };
    this.registrations = [REVIEW_SCHEME, VIEW_SCHEME].map((scheme) =>
      vscode.workspace.registerTextDocumentContentProvider(scheme, provider),
    );
  }

  /** Opens an edit that waits for approval `approval`. */
  async review(approval: string, diff: FileDiff): Promise<void> {
    await this.open(REVIEW_SCHEME, approval, diff, "proposed by Crumb");
  }

  /** Opens the diff of a finished tool call. */
  async view(toolCallId: string, diff: FileDiff): Promise<void> {
    const owner = `tool:${toolCallId}`;
    const index = this.viewers.indexOf(owner);
    if (index >= 0) {
      this.viewers.splice(index, 1);
    }
    this.viewers.push(owner);
    while (this.viewers.length > MAX_VIEWED) {
      this.release(this.viewers.shift() ?? "");
    }
    await this.open(VIEW_SCHEME, owner, diff, "changed by Crumb");
  }

  /** The approval a review document belongs to. */
  approvalOf(uri: vscode.Uri): string | undefined {
    if (uri.scheme !== REVIEW_SCHEME) {
      return undefined;
    }
    for (const [owner, uris] of this.owned) {
      if (uris.has(uri.toString())) {
        return owner;
      }
    }
    return undefined;
  }

  /** Closes the review editors of an approval and drops their text. */
  async close(approval: string): Promise<void> {
    const uris = this.owned.get(approval);
    if (!uris) {
      return;
    }
    const tabs = vscode.window.tabGroups.all
      .flatMap((group) => group.tabs)
      .filter((tab) => tab.input instanceof vscode.TabInputTextDiff && uris.has(tab.input.modified.toString()));
    this.release(approval);
    if (tabs.length) {
      await vscode.window.tabGroups.close(tabs, true);
    }
  }

  /** Drops the text of every finished tool call. */
  forgetViewed(): void {
    for (const owner of this.viewers.splice(0)) {
      this.release(owner);
    }
  }

  dispose(): void {
    for (const registration of this.registrations) {
      registration.dispose();
    }
    this.texts.clear();
    this.owned.clear();
  }

  private async open(scheme: string, owner: string, diff: FileDiff, label: string): Promise<void> {
    // A fresh path each time, so VS Code never shows a stale cached document.
    const key = `/${++this.generation}`;
    const name = diff.path.split(/[\\/]/).pop() || "file";
    const left = vscode.Uri.from({ scheme, path: `${key}/old/${name}` });
    const right = vscode.Uri.from({ scheme, path: `${key}/new/${name}` });
    this.texts.set(left.toString(), diff.oldText ?? "");
    this.texts.set(right.toString(), diff.newText);
    const uris = this.owned.get(owner) ?? new Set<string>();
    uris.add(left.toString());
    uris.add(right.toString());
    this.owned.set(owner, uris);
    const shown = vscode.workspace.asRelativePath(diff.path);
    const title = diff.oldText === null ? `${shown} (new file, ${label})` : `${shown} (${label})`;
    await vscode.commands.executeCommand("vscode.diff", left, right, title);
  }

  private release(owner: string): void {
    for (const uri of this.owned.get(owner) ?? []) {
      this.texts.delete(uri);
    }
    this.owned.delete(owner);
  }
}

/** The `diff` blocks of a tool call's content. */
export function diffBlocks(content: unknown): FileDiff[] {
  if (!Array.isArray(content)) {
    return [];
  }
  return content.flatMap((block: unknown) => {
    const candidate = block as { type?: unknown; path?: unknown; oldText?: unknown; newText?: unknown };
    if (
      candidate?.type !== "diff" ||
      typeof candidate.path !== "string" ||
      typeof candidate.newText !== "string" ||
      (candidate.oldText !== null && candidate.oldText !== undefined && typeof candidate.oldText !== "string")
    ) {
      return [];
    }
    return [{ path: candidate.path, oldText: candidate.oldText ?? null, newText: candidate.newText }];
  });
}
