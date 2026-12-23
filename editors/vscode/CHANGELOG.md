# Changelog

All notable changes to the Crumb extension for VS Code. The extension has its
own version number; each entry states the minimum Crumb version it needs.

## 0.1.0 - Unreleased

First release. Needs Crumb 1.4.1 or later.

- Chat with Crumb's agent from a view in the activity bar. The extension
  starts `crumb acp` and talks to it over the Agent Client Protocol.
- Replies stream in as Markdown, with reasoning and tool calls as
  collapsible blocks.
- Crumb's permission requests open as dialogs.
- Commands: New Session, Stop the Current Turn, Sign In and Show Log.
- `crumb.path` setting for a `crumb` executable outside `PATH`.
- Needs a trusted workspace; stays off in Restricted Mode.
