// Coming back after a crash: which chat session was active, whether the
// window closed cleanly, and restarting `crumb acp` when it dies.
//
// Nothing here sends a prompt. Recovery reopens the session and shows its
// conversation; the user decides what to send next.

import * as fs from "fs";
import * as path from "path";

/** The workspaceState key of the active session record. */
export const RECORD_KEY = "crumb.activeSession";

/** A record older than this is not recovered. */
export const STALE_AFTER_MS = 24 * 60 * 60 * 1000;

/** Waits before each restart of a `crumb acp` that died; one entry per try. */
export const RESTART_DELAYS_MS = [1000, 3000, 9000];

/** Sent for a plain "continue" after a turn was cut off, like the terminal's /continue. */
export const CONTINUE_PROMPT =
  "The previous turn was interrupted before it finished: the editor or Crumb stopped unexpectedly. " +
  "Before redoing anything, check what already happened: run `git status` and `git diff`, and read " +
  "the files you were changing. Then continue the task from where it stopped, without repeating work " +
  "that is already done.";

/** The chat session this window was using, kept so it can come back after a crash. */
export interface ActiveSession {
  sessionId: string;
  /** The workspace folder the session runs in. */
  folder: string;
  /** A prompt was sent and its turn had not ended. */
  turnInProgress: boolean;
  /** When the record last changed, in milliseconds since the epoch. */
  lastActive: number;
  /** The extension was deactivated normally after the last change. */
  cleanShutdown: boolean;
}

/** The part of `vscode.Memento` the record needs. */
export interface StateStore {
  get<T>(key: string): T | undefined;
  update(key: string, value: unknown): Thenable<void>;
}

/**
 * The active session record. It lives in workspaceState and, when the
 * workspace has a storage folder, in a small file written at once: VS Code
 * saves workspaceState in the background, so a killed window can lose its
 * last updates.
 */
export class SessionRecord {
  private frozen = false;

  constructor(
    private readonly store: StateStore,
    private readonly file?: string,
    private readonly now: () => number = Date.now,
  ) {}

  get(): ActiveSession | undefined {
    if (this.file) {
      try {
        return parseRecord(JSON.parse(fs.readFileSync(this.file, "utf8")));
      } catch (error) {
        if ((error as NodeJS.ErrnoException).code === "ENOENT") {
          return undefined;
        }
      }
    }
    return parseRecord(this.store.get(RECORD_KEY));
  }

  /** The chat opened or resumed `sessionId` in `folder`; `interrupted` keeps a cut-off turn marked. */
  opened(sessionId: string, folder: string, interrupted = false): void {
    this.write({ sessionId, folder, turnInProgress: interrupted, lastActive: this.now(), cleanShutdown: false });
  }

  turnStarted(): void {
    this.change({ turnInProgress: true });
  }

  turnEnded(): void {
    this.change({ turnInProgress: false });
  }

  /** The chat left its session on purpose (new chat, moved to the terminal, signed out). */
  closed(): void {
    this.write(undefined);
  }

  /** The extension is deactivating normally. A turn still running stays marked as cut off. */
  shutdown(): void {
    this.change({ cleanShutdown: true });
    this.frozen = true;
  }

  private change(fields: Partial<ActiveSession>): void {
    const record = this.get();
    if (record) {
      this.write({ ...record, ...fields, lastActive: this.now() });
    }
  }

  private write(record: ActiveSession | undefined): void {
    if (this.frozen) {
      return;
    }
    void this.store.update(RECORD_KEY, record);
    if (!this.file) {
      return;
    }
    try {
      if (record) {
        fs.mkdirSync(path.dirname(this.file), { recursive: true });
        fs.writeFileSync(this.file, JSON.stringify(record));
      } else {
        fs.rmSync(this.file, { force: true });
      }
    } catch {
      // workspaceState still has it.
    }
  }
}

function parseRecord(value: unknown): ActiveSession | undefined {
  const record = value as Partial<ActiveSession> | undefined;
  if (
    !record ||
    typeof record.sessionId !== "string" ||
    !record.sessionId ||
    typeof record.folder !== "string" ||
    typeof record.lastActive !== "number"
  ) {
    return undefined;
  }
  return {
    sessionId: record.sessionId,
    folder: record.folder,
    turnInProgress: record.turnInProgress === true,
    lastActive: record.lastActive,
    cleanShutdown: record.cleanShutdown === true,
  };
}

/** A session to bring back, and whether its last turn was cut off. */
export interface Recovery {
  record: ActiveSession;
  interrupted: boolean;
  /** The session is open in the chat again. */
  loaded: boolean;
}

/**
 * Whether to bring `record`'s session back when the extension starts: after
 * an exit without a clean shutdown, or with a turn still running, within
 * the last day, in a folder that is still open, and with
 * `crumb.recoverAfterCrash` on.
 */
export function recoveryFor(
  record: ActiveSession | undefined,
  options: { now: number; enabled: boolean; folders: readonly string[] },
): Recovery | undefined {
  if (!options.enabled || !record) {
    return undefined;
  }
  if (record.cleanShutdown && !record.turnInProgress) {
    return undefined;
  }
  const age = options.now - record.lastActive;
  if (age > STALE_AFTER_MS || age < -STALE_AFTER_MS) {
    return undefined;
  }
  if (!options.folders.includes(record.folder)) {
    return undefined;
  }
  return { record, interrupted: record.turnInProgress, loaded: false };
}

/** A bare "continue" or "resume", as typed. */
export function isContinue(text: string): boolean {
  return /^(continue|resume|go on|carry on)[.!]*$/i.test(text.trim());
}

/**
 * Where a message goes while a recovery is pending: `load` is the session to
 * reopen first, if it is not open yet, and `text` what to send. A bare
 * "continue" after a cut-off turn becomes the continue prompt.
 */
export function routeMessage(text: string, recovery: Recovery | undefined): { load?: ActiveSession; text: string } {
  if (!recovery) {
    return { text };
  }
  return {
    load: recovery.loaded ? undefined : recovery.record,
    text: recovery.interrupted && isContinue(text) ? CONTINUE_PROMPT : text,
  };
}

/** Restarts of `crumb acp` left until a turn succeeds again. */
export class RestartBudget {
  private used = 0;

  constructor(private readonly delays: readonly number[] = RESTART_DELAYS_MS) {}

  /** The wait before the next try, or `undefined` once every try is spent. */
  next(): number | undefined {
    return this.used < this.delays.length ? this.delays[this.used++] : undefined;
  }

  /** A turn ended normally, so later deaths get every try again. */
  reset(): void {
    this.used = 0;
  }
}

export type RestartOutcome = "restored" | "gaveUp" | "dropped";

/**
 * Tries `run` after each of the budget's waits until it succeeds. Stops with
 * `dropped` when `wanted` turns false during a wait (the user started another
 * session, or the extension is going away).
 */
export async function restartWithBackoff(
  budget: RestartBudget,
  run: () => Promise<void>,
  options: {
    wait?: (ms: number) => Promise<void>;
    wanted: () => boolean;
    failed?: (error: unknown, attempt: number) => void;
  },
): Promise<RestartOutcome> {
  const wait = options.wait ?? ((ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms)));
  for (let attempt = 1; ; attempt++) {
    const delay = budget.next();
    if (delay === undefined) {
      return "gaveUp";
    }
    await wait(delay);
    if (!options.wanted()) {
      return "dropped";
    }
    try {
      await run();
      return "restored";
    } catch (error) {
      options.failed?.(error, attempt);
    }
  }
}
