# Documentation Map

This directory contains release-facing documentation and stable maintenance
knowledge. It is not a development journal.

## User documentation

- [Script guide](script-guide.md) (translated from the Japanese master [script-guide.ja.md](script-guide.ja.md))
- [IDE user guide](ide-guide.md) (translated from the Japanese master [ide-guide.ja.md](ide-guide.ja.md))
- [Generated Rhai API reference](../api/generated/rhai-api.md)
- [MCP startup authorization](mcp-start.md)
- [MCP server reference](mcp-reference.md)
- [Release checklist](release-checklist.md)
- [Licensing policy](licensing.md)
- [Third-party software inventory](third-party-software.md)

## Architecture

- [Rhai API](architecture/rhai-api.md)
- [Matching](architecture/matching.md)
- [Window locators](architecture/window-locators.md)
- [IDE](architecture/ide.md)
- [MCP server](architecture/mcp.md)

## Maintenance

- [Windows capture and UI Automation](maintenance/windows-capture-and-uia.md)
- [Windows input reliability](maintenance/windows-input.md)
- [MCP operational lessons](maintenance/mcp-lessons.md)
- [Performance decisions](maintenance/performance-decisions.md)
- [Scale matching findings](maintenance/scale-matching-findings.md)
- [Testing strategy](testing.md)

## Editing rules

`api/rhai-api.toml` is the only hand-maintained source for the public Rhai API
catalog. Generated API Markdown and JSON must not be edited directly.

Keep current behavior in the documents above. Do not add dated implementation
plans, agent transcripts, or round-by-round test reports to this directory.
Record durable failure causes, rejected approaches, regression tests, and
revisit criteria in the relevant architecture or maintenance document; Git
history preserves the chronology.

Files marked "Legacy Path" are temporary compatibility pages for links in the
root README and agent briefing. Do not add new content to them. Remove them
after those root links have been migrated.

Documentation in this directory is written in English except for the Japanese
masters `script-guide.ja.md` and `ide-guide.ja.md`.

## Japanese masters and English translations

Three documents are kept in two languages, with Japanese as the master:

| Japanese master | English translation |
|---|---|
| `README.ja.md` (repository root) | `README.md` |
| `docs/script-guide.ja.md` | `docs/script-guide.md` |
| `docs/ide-guide.ja.md` | `docs/ide-guide.md` |

- Humans and AI agents may both edit a Japanese master.
- Every change to a master is carried into its English translation in the same
  change (the same commit), so the two never wait on each other.
- The English translation is never edited on its own, and changes are never
  ported from it back into the master. To fix the English, fix the Japanese
  and translate again.

**If the two drift apart, drop the Japanese.** Japanese masters exist only
while each pair stays in step. If a pair ever diverges so far that bringing it
back means more than translating the latest changes, do not reconcile it:
make the English file the only version, delete the `.ja.md` file, and update
this section, the file headers and the links that point at it. Keeping one
accurate language beats keeping two that disagree.
