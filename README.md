# Enigma Narrative editor (prototype)

A Tauri 2 + Leptos (Rust/WASM) UI for writing Enigma Narrative XML: supplements, and the
monster, magic item, spell and license files they use. It writes what the `encompile`
compiler reads.

## Run

```sh
rustup target add wasm32-unknown-unknown
cargo install trunk --version "~0.21" --locked   # 0.22 needs rustc 1.96+
cargo install tauri-cli --version "^2" --locked
cargo tauri dev
```

`cargo tauri dev` is for development only: its executable (`target\debug\enigma-editor.exe`)
loads the UI from trunk's dev server on localhost:1420, so it shows nothing when run on its own.

## Build a standalone app

```powershell
.\build-release.ps1            # the .exe and an installer
.\build-release.ps1 -NoBundle  # just the .exe (faster)
```

This runs `cargo tauri build`, which compiles the UI with `trunk build --release` and embeds
it in a release executable. The script copies the results to `release\`:

- `release\Enigma Narrative Editor.exe`: a single file. Double-click it, pin it, or copy it anywhere.
- `release\Enigma Narrative Editor_<version>_x64-setup.exe`: an NSIS installer with a Start menu
  entry and an uninstaller.

At run time the app needs WebView2 (part of Windows 10/11) and, for validation, `uv`
(PDF export and the stat block preview also need pdflatex and the dndbook class). A
double-clicked app looks for `uv` on PATH, then in `%USERPROFILE%\.local\bin`,
`%USERPROFILE%\.cargo\bin` and `%LOCALAPPDATA%\Programs\uv`. Its settings and validation venv live
in `%APPDATA%\com.enigmanarrative.editor` and `%LOCALAPPDATA%\com.enigmanarrative.editor`, shared
with dev builds.

## How it works

- **Project**: any folder. `enigma-project.toml` at its root records the schemas folder and
  the compiler folder (relative paths). Opening an unconfigured folder asks for both,
  suggesting `schemas/` and `compiler/` found by walking up.
- **New supplement**: makes `<folder>/adventure.xml` (adventure, campaign, anthology) or
  `<folder>/supplement.xml` (every other type), a minimal schema-valid skeleton. The toolbar
  and a folder's right-click menu also make monster, magic item and spell files.
- **Opening a file** (right-click > Open, or double-click): the root must be `<supplement>`,
  `<monsters>`, `<magicItem>`, `<spell>` or `<license>` and name that kind's schema, then it's
  XSD-validated with lxml via `uv run --project <compiler>`. The Python env lives in the app cache folder
  (`UV_PROJECT_ENVIRONMENT`), so the compiler's own `.venv` is untouched. Failures aren't opened.
- **Layout**: file tabs on top; vertical tabs on the left for File system / File structure /
  Preview; the main area shows the selected element's form, or its source, re-indented and
  highlighted.
- **Applying a change**: forms apply when you leave them, or with Ctrl+Enter. The change is
  validated against the schema first, and the file is written only if it's still valid;
  otherwise nothing is written and the Problems panel says why.
- **Prose**: refs and tags show as chips. Ctrl+K inserts one: the file's reference entries,
  global data values (found by id or by text), chapters and figures, the SRD and project
  library, and the other tags. The B, I and U buttons (Ctrl+B, Ctrl+I, Ctrl+U) format the
  selection, or what's typed next. Blue underlines mark names that could be refs; red ones,
  words that aren't in the dictionary or the project's `enigma-words.txt`.
- **Preview** (monster files): the stat block the selection is in (else the file's first), as
  the book prints it, one column wide. The compiler builds it (`python -m encompile.preview`,
  through the same uv environment as the validator), pdflatex sets it, and it's cropped to the
  block. While the tab is showing, every applied change prints it again; the last picture stays
  up, faded, until the new one is ready. Needs pdflatex and the dndbook class.
- **Export PDF** (toolbar; supplements and monster files): runs `python -m encompile FILE --pdf`,
  so the PDF and the compiler's other files are written beside the open one. Compiler warnings
  are shown when it's done. Needs pdflatex and the dndbook class.
- **Import** (supplements): "Import chapter…" on the supplement's page, or "Paragraph from
  another supplement…" in a section's "+ other below…" menu. The other file must validate
  against the same schema. A chapter's sections and paragraphs can be left out. What the text
  names that isn't in this supplement (reference entries, global values, tables, parcels) is
  either imported too or replaced with a `<placeholder>`, which prints as a bold italic TBD.
  Relative paths are rewritten, and an id already used here for something else is changed.

## Layout

- `shared/` types and pure code used by both sides: reading the XML, and planning every edit
- `src-tauri/` backend commands: project config, listing, creation, validating and writing,
  the name library, the preview
- `src/` Leptos frontend: the forms, the prose editor, the panels
- `e2e/` end-to-end tests

Tests: `cargo test -p shared -p enigma-editor`; against the real repo:
`cargo test -p enigma-editor real -- --ignored`. End-to-end tests (Playwright driving the
built app): `cd e2e; uv run pytest`, see [e2e/README.md](e2e/README.md).
