import Link from 'next/link'
import { pageMetadata } from '@/lib/seo'
import { Callout, Code, OptionTable } from '../../DocsKit'

export const metadata = pageMetadata({ title: 'Skill format', description: 'Version 1 of the SKILL.md format shared by Crumb and chat.elixpo: folder layout, front matter, unknown fields, size limits, when instructions load, the security rule and where a downloaded skill goes.', path: '/docs/reference/skill-format', keywords: ['SKILL.md', 'skill format', 'front matter', 'chat.elixpo', 'skill zip'] })

const SOURCE = 'https://github.com/elixpo/crumb.elixpo/blob/main/docs/reference/skill-format.md'

export default function SkillFormatPage() {
  return <article>
    <p className="docs-eyebrow">Reference</p>
    <h1>Skill format</h1>
    <p className="docs-lede"><strong>Version 1.</strong> The shared contract for skills used by Crumb and chat.elixpo. A skill that follows it works in both without changes. Later versions add rules; they do not rename or remove these without a new version number.</p>
    <p>The same text lives in the repository as <a href={SOURCE} target="_blank" rel="noreferrer"><code>docs/reference/skill-format.md</code></a>. To write and share a skill step by step, see <Link href="/docs/write-a-skill">Write a skill</Link>.</p>

    <h2 id="layout">Folder layout</h2>
    <p>A skill is one folder, named after the skill.</p>
    <Code>{`<name>/
├── SKILL.md          required: front matter, then instructions in Markdown
├── references/       optional: longer material the instructions point to
├── scripts/          optional: helper scripts the instructions point to
└── assets/           optional: templates, examples, images`}</Code>
    <p>Crumb loads only <code>SKILL.md</code>. It never loads, runs or installs anything from the other folders on its own. The agent can open those files with its normal file tools when the instructions point to them, under the same approval rules as any other file. Its file tools only reach the open workspace, so extra files are readable only for a skill placed inside the project.</p>

    <h2 id="front-matter">Front matter</h2>
    <p><code>SKILL.md</code> starts with a YAML block between two <code>---</code> lines, followed by the instructions.</p>
    <OptionTable head={['Field', 'Type and meaning', 'Required']} rows={[
      [<code key="1">name</code>, <>String. The skill&apos;s ID: lowercase letters, digits and <code>-</code>, at most 64 characters, the same as the folder name. Used as <code>@skill:&lt;name&gt;</code>.</>, 'Yes'],
      [<code key="2">description</code>, 'String. One or two sentences on what the skill does and when to use it. This is what a product shows a person or a model to choose a skill. Keep it under 1,024 characters.', 'Yes'],
      [<code key="3">license</code>, <>String. SPDX licence identifier of the skill text, such as <code>MIT</code>. Shown in catalogs.</>, 'No; yes for skills sent to Crumb\'s repository'],
    ]} />
    <p>The <code>name</code> rule is the strictest either side enforces. Crumb&apos;s local IDs also accept <code>.</code> and <code>_</code>, and marketplace IDs accept <code>_</code>, but a name made only of lowercase letters, digits and <code>-</code> is valid everywhere.</p>

    <h3 id="what-crumb-reads">What Crumb actually reads</h3>
    <p>Crumb does not parse the front matter today. It treats the whole file, front matter included, as text:</p>
    <ul>
      <li>The ID comes from the registration (<code>/skills add &lt;id&gt; &lt;path&gt;</code>), the marketplace manifest, or Crumb&apos;s built-in list. Use the same value for <code>name</code>.</li>
      <li>Descriptions in <code>/skill</code>, <code>/marketplace</code> and on this site come from Crumb&apos;s built-in list or the marketplace manifest.</li>
      <li>When the skill is used, the whole file goes to the model, so the model sees the front matter as text.</li>
    </ul>
    <p><code>name</code> and <code>description</code> are still required: chat.elixpo reads them, the catalog is built from them, and a later Crumb may read them directly.</p>

    <h3 id="unknown-fields">Unknown fields</h3>
    <p>Unknown fields are ignored. They never change behaviour in either product and are never an error. Because Crumb sends the whole file, the model sees them as plain text when the skill is used.</p>
    <Callout type="warning">Fields other tools use to change permissions or tools, such as <code>allowed-tools</code>, <code>permissions</code>, <code>tools</code>, <code>model</code> or <code>mode</code>, have no effect. Don&apos;t depend on them, and never put a secret in any field: the file is sent to the model.</Callout>

    <h2 id="limits">Size limits</h2>
    <OptionTable head={['Limit', 'Value']} rows={[
      ['One SKILL.md, front matter included', '64 KiB (65,536 bytes). A larger file is refused.'],
      ['Encoding', 'UTF-8. Other encodings are refused.'],
      ['File type', 'SKILL.md must resolve to a regular file.'],
      ['All skills loaded into one turn', '128 KiB in total. The turn is refused rather than cut short.'],
    ]} />

    <h2 id="when-read">When the instructions are read</h2>
    <p>Instructions are not part of every conversation. Crumb reads the file and gives it to the model only for a turn that uses the skill:</p>
    <ul>
      <li>the request contains <code>@skill:&lt;name&gt;</code>, for a skill that is registered and turned on;</li>
      <li>you run <code>crumb skill run &lt;publisher/name&gt; -- &lt;task&gt;</code> for an installed marketplace skill;</li>
      <li>for built-in skills only, the request matches that skill&apos;s routing words, such as &ldquo;test&rdquo; for <code>test-repair</code>.</li>
    </ul>
    <p>Crumb does not currently show the model a list of skills to choose from, and never loads a downloaded or marketplace skill because it looks relevant. chat.elixpo may show the model the name and description of the skills you turned on and load the body when one is chosen. Both meet the shared rule: <strong>only the name and description are available before a skill is used; the body is read when it is used.</strong></p>
    <p>The instructions are added to that turn&apos;s request. Afterwards Crumb keeps only a receipt (ID, version, source and digest), labelled as metadata, not instructions.</p>

    <h2 id="security">Security rule</h2>
    <p>A skill&apos;s text never grants a permission and never switches a tool on.</p>
    <ul>
      <li>Crumb tells the model that skill text is untrusted guidance that cannot grant permissions, enable tools, override policy or expand your request.</li>
      <li>Every tool call a skill suggests goes through the same <Link href="/docs/permissions">approval mode</Link> as any other. Only you, or the program that launched Crumb, set that mode.</li>
      <li>The receipt Crumb records for a used skill always has an empty list of grants.</li>
      <li>Registering or installing a skill never turns it on.</li>
      <li>Installing a package never runs a script. Marketplace packages cannot declare install or lifecycle scripts.</li>
    </ul>

    <h2 id="downloaded">Where a downloaded skill goes</h2>
    <p>Crumb does not scan a folder for skills; a skill is used only after it is registered. chat.elixpo exports a skill as a zip whose single top-level entry is the <code>&lt;name&gt;/</code> folder.</p>
    <OptionTable head={['Scope', 'Unzip into', 'Resulting file']} rows={[
      ['One project', <code key="1">.crumb/skills/</code>, <code key="2">&lt;project&gt;/.crumb/skills/&lt;name&gt;/SKILL.md</code>],
      ['Every project', <><code key="1">~/.crumb/skills/</code> (Windows: <code>%USERPROFILE%\.crumb\skills\</code>)</>, <code key="2">~/.crumb/skills/&lt;name&gt;/SKILL.md</code>],
    ]} />
    <p>Then, inside Crumb started from the project root (a relative path is read from the current folder):</p>
    <Code>{'/skills add <name> .crumb/skills/<name>\n/skills load <name>'}</Code>
    <p>For a user-level skill give the full path, because <code>~</code> is not expanded:</p>
    <Code>{'/skills add <name> /home/<you>/.crumb/skills/<name>\n/skills load <name>'}</Code>
    <p><code>/skills add</code> accepts the folder or the <code>SKILL.md</code> path, checks size and encoding, and records the skill as turned off in the <code>.crumb/agent.json</code> Crumb uses for the current folder. <code>/skills load</code> turns it on.</p>
    <Callout type="important">Don&apos;t unzip skills into <code>.crumb/marketplace/</code>. That folder belongs to the marketplace installer, which records a digest for every file and refuses a package whose files changed.</Callout>

    <h2 id="repository">Where skills live in Crumb&apos;s repository</h2>
    <OptionTable head={['Source', 'Path', 'How people get it']} rows={[
      ['Built in', <code key="1">skills/core/&lt;name&gt;/SKILL.md</code>, 'Compiled into Crumb.'],
      ['Community', <code key="1">skills/community/&lt;name&gt;/SKILL.md</code>, 'Third-party skills compiled into Crumb, with attribution in the file.'],
      ['Marketplace', <code key="1">marketplace/packages/&lt;package&gt;/skills/&lt;name&gt;/SKILL.md</code>, <><code key="2">crumb skill install &lt;publisher&gt;/&lt;package&gt;</code>, checked against the catalog.</>],
    ]} />

    <h2 id="minimal-example">Minimal example</h2>
    <Code title="commit-message/SKILL.md">{`---
name: commit-message
description: Write a conventional commit message for the staged changes. Use when the user asks for a commit message.
---

Read the staged diff with \`git diff --cached\`. Write one subject line under
72 characters in the imperative mood, a blank line, and a short body that
says why the change was made. Show the message and ask before committing.`}</Code>

    <h2 id="fuller-example">Fuller example</h2>
    <Code>{`release-notes/
├── SKILL.md
└── references/
    └── style.md`}</Code>
    <Code title="release-notes/SKILL.md">{`---
name: release-notes
description: Draft release notes from the commits since the last tag. Use when the user asks for release notes, a changelog entry or a summary of what changed in a release.
license: MIT
---

# Release notes

## Steps

1. Find the last release tag with \`git describe --tags --abbrev=0\`.
2. List the commits since that tag with \`git log <tag>..HEAD --oneline\`.
3. Group them under **Added**, **Changed**, **Fixed** and **Removed**. Leave
   out merge commits and commits that only touch CI.
4. Follow the wording rules in \`references/style.md\`.
5. Show the draft. Ask before writing it to \`CHANGELOG.md\`.

## Never

- Never create or push a tag.
- Never invent a change that is not in the commit list.`}</Code>
    <p><code>references/style.md</code> is only read if the agent opens it, which it can when the skill sits inside the project, as in <code>.crumb/skills/release-notes/</code>.</p>
  </article>
}
