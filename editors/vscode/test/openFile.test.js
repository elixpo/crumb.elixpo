const test = require("node:test");
const assert = require("node:assert");
const { openFileNote, withoutOpenFileNote } = require("../out/openFile");

test("the note names the open file and the selected lines", () => {
  assert.strictEqual(openFileNote(undefined), undefined);
  assert.match(openFileNote("docs/faq.md"), /`docs\/faq\.md` open in the editor\./);
  assert.match(openFileNote("a.rs", { start: 3, end: 9 }), /with lines 3-9 selected/);
  assert.match(openFileNote("a.rs", { start: 4, end: 4 }), /with line 4 selected/);
});

test("a replayed message shows only what the user typed", () => {
  const note = openFileNote("faq.md");
  assert.strictEqual(withoutOpenFileNote(`what's in this file?\n\n${note}`), "what's in this file?");
  assert.strictEqual(withoutOpenFileNote(`${note}\n\nhello`), "hello");
  assert.strictEqual(withoutOpenFileNote("plain"), "plain");
});
