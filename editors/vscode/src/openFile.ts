// The editor's open file, sent with each message as a short note so Crumb
// knows what "this file" means without the user attaching it. Only the path and
// the selected lines go along, never the contents.

const NOTE = /\s*<editor-context>[\s\S]*?<\/editor-context>\s*/g;

/** Selected lines, 1-based and inclusive. */
export interface Lines {
  start: number;
  end: number;
}

/** The note for the open file at `path`, or `undefined` when there is none. */
export function openFileNote(path: string | undefined, lines?: Lines): string | undefined {
  if (!path) {
    return undefined;
  }
  let where = "";
  if (lines) {
    where = lines.start === lines.end ? ` with line ${lines.start} selected` : ` with lines ${lines.start}-${lines.end} selected`;
  }
  return `<editor-context>The user has \`${path}\` open in the editor${where}. "This file" means that file; read it when the question needs it.</editor-context>`;
}

/** A sent message without the open-file note, as the user typed it. */
export function withoutOpenFileNote(text: string): string {
  return text.replace(NOTE, (match, offset: number, whole: string) =>
    offset === 0 || offset + match.length === whole.length ? "" : "\n\n",
  );
}
