# Farol

A native code editor written in Rust. No browser engine inside: the interface is drawn with
[egui](https://github.com/emilk/egui) on OpenGL and exposed to screen readers through
[AccessKit](https://accesskit.dev) (AT-SPI on Linux, UI Automation on Windows).

- Finds a language server when you open a known file type, and downloads one if you have none
- Integrated terminal that screen readers can follow, with its output available as plain text
- Brackets and quotes close themselves while you type
- Everything works from the keyboard, and every command below can be remapped
- Dark, light and high contrast themes, zoom, and the Atkinson Hyperlegible fonts

## Install

Linux (Debian, Ubuntu and derivatives):

```bash
sudo apt install ./farol_0.3.0_amd64.deb
```

Windows: run `farol-0.3.0-setup.exe`. It installs for your user only and needs no administrator rights.
The setup is not signed, so SmartScreen may ask you to confirm. `farol-0.3.0-portable.exe` runs without installing.

## Language servers

A server is looked for in this order: the command in your settings, your `PATH`, Farol's own folder, and
then a download. Downloads go to `~/.local/share/farol` or `%LOCALAPPDATA%\farol`, never to system folders.

| Language | Server | How it is obtained |
|---|---|---|
| TypeScript, JavaScript | typescript-language-server | npm |
| Python | Pyright | npm |
| Java | Eclipse JDT LS | eclipse.org; also Java 21 if you have no Java 21 or newer |
| Ruby | Ruby LSP | `gem`; Ruby itself must be installed |
| Rust | rust-analyzer | rustup, or GitHub releases |
| Go | gopls | `go install`; Go itself must be installed |
| C, C++ | clangd | PyPI package |
| HTML, CSS, JSON, YAML, Bash | the usual servers | npm |
| Lua, Zig, PHP, C#, Kotlin | lua-language-server, zls, phpactor, csharp-ls, kotlin-language-server | used if found on `PATH` |

Servers from npm need Node.js. If you have none, Farol downloads its own copy.
Turn downloads off in Settings, Language servers. To use another program:

```json
{
  "languageServers": {
    "servers": { "pyright": { "command": ["pylsp"] } }
  }
}
```

A language server runs code and may load plugins from the folder you open, so open only folders you trust.

## Accessibility

- `F6` moves between file tree, editor and bottom panel; `F10` opens the menu bar.
- `Ctrl+M` makes Tab move focus instead of indenting.
- `F8` goes to the next problem and reads it. Moving onto a line with a problem reads it too.
- Suggestions open in a list at the cursor, and screen readers follow the arrow keys through it. See [Suggestions](#suggestions).
- `Ctrl+I` reads the type and documentation of the symbol at the cursor.
- `Ctrl+Shift+R` opens the terminal output as text you can review line by line.
- Status messages and new terminal output are announced. Both can be turned off in Settings.

## Settings

`Ctrl+,` opens the settings page and `Ctrl+Shift+,` opens `settings.json`, found at
`~/.config/farol/settings.json` or `%APPDATA%\farol\settings.json`.

## Suggestions

With a language server running, a list of methods, functions and other names opens at the cursor while you type,
or when you press `Ctrl+Space`.

| Key | What it does |
|---|---|
| `Up`, `Down`, `Page Up`, `Page Down` | Move through the list |
| `Enter` or `Tab` | Insert the selected item |
| `Escape` | Close the list and go back to the editor |

Typing more letters narrows the list. When the list opens by itself, its first item is announced and the screen reader
stays in the editor. It moves to the list when you press one of the arrow keys, or right away with `Ctrl+Space`.

## Brackets and quotes

Typing `(`, `[`, `{`, `"`, `'` or a backtick adds the closing one, where the language uses it. Typing the closing
one steps over it, and Backspace in an empty pair removes both. With text selected, the pair goes around it.
Enter between `{` and `}` opens an indented block.

Turn this off in Settings, or with `"autoClosePairs": false` under `"editor"` in `settings.json`.

## Shortcuts

Press `F1` in the editor to see or change them. In the file they look like this; an empty text removes a shortcut:

```json
{
  "keybindings": { "terminal.toggle": "Ctrl+J", "edit.selectLine": "" }
}
```

Shortcuts not marked for the terminal go to the shell while the terminal has focus, so `Ctrl+R` or `Ctrl+W` keep
their shell meaning. Copy, cut, paste and select all use the system keys and can't be remapped.

### File

| Command | Default | Works in the terminal | Id |
|---|---|---|---|
| New file | `Ctrl+N` |  | `file.new` |
| Open file | `Ctrl+O` |  | `file.open` |
| Open folder | `Ctrl+Shift+O` | yes | `file.openFolder` |
| Save | `Ctrl+S` |  | `file.save` |
| Save as | `Ctrl+Shift+S` |  | `file.saveAs` |
| Save all | `Ctrl+Alt+S` | yes | `file.saveAll` |
| Close file | `Ctrl+W` |  | `file.close` |
| Quit | `Ctrl+Q` |  | `app.quit` |

### Edit

| Command | Default | Works in the terminal | Id |
|---|---|---|---|
| Undo | `Ctrl+Z` |  | `edit.undo` |
| Redo | `Ctrl+Y` |  | `edit.redo` |
| Toggle comment | `Ctrl+/` |  | `edit.toggleComment` |
| Duplicate line or selection | `Ctrl+D` |  | `edit.duplicateLine` |
| Delete line | `Ctrl+Shift+K` |  | `edit.deleteLine` |
| Move line up | `Alt+Up` |  | `edit.moveLineUp` |
| Move line down | `Alt+Down` |  | `edit.moveLineDown` |
| Select line | `Ctrl+L` |  | `edit.selectLine` |
| Indent line | `Ctrl+]` |  | `edit.indent` |
| Outdent line | `Ctrl+[` |  | `edit.outdent` |

### Find

| Command | Default | Works in the terminal | Id |
|---|---|---|---|
| Find in file | `Ctrl+F` |  | `find.inFile` |
| Replace in file | `Ctrl+H` |  | `find.replace` |
| Next match | `F3` |  | `find.next` |
| Previous match | `Shift+F3` |  | `find.previous` |
| Find in all files of the folder | `Ctrl+Shift+F` | yes | `find.inFolder` |

### Go

| Command | Default | Works in the terminal | Id |
|---|---|---|---|
| Go to file | `Ctrl+P` |  | `go.file` |
| Go to line | `Ctrl+G` |  | `go.line` |
| Go to symbol in file | `Ctrl+R` |  | `go.symbol` |
| Go to definition | `F12` |  | `go.definition` |
| Find all references | `Shift+F12` |  | `go.references` |
| Go back | `Alt+Left` |  | `go.back` |
| Go forward | `Alt+Right` |  | `go.forward` |
| Next problem | `F8` |  | `go.nextProblem` |
| Previous problem | `Shift+F8` |  | `go.previousProblem` |
| Next open file | `Ctrl+Tab` |  | `go.nextOpenFile` |
| Previous open file | `Ctrl+Shift+Tab` |  | `go.previousOpenFile` |

### Code

| Command | Default | Works in the terminal | Id |
|---|---|---|---|
| Suggest completions | `Ctrl+Space` |  | `code.complete` |
| Describe symbol at cursor | `Ctrl+I` |  | `code.hover` |
| Rename symbol | `F2` |  | `code.rename` |
| Format file | `Alt+Shift+F` |  | `code.format` |
| Restart or reinstall language server | none | yes | `code.restartServer` |
| Show language server log | none | yes | `code.serverLog` |

### Terminal

| Command | Default | Works in the terminal | Id |
|---|---|---|---|
| Open or close terminal | `Ctrl+T` | yes | `terminal.toggle` |
| New terminal | `Ctrl+Shift+T` | yes | `terminal.new` |
| Close current terminal | none | yes | `terminal.close` |
| Read terminal output as text | `Ctrl+Shift+R` | yes | `terminal.readOutput` |
| Copy from terminal | `Ctrl+Shift+C` | yes | `terminal.copy` |
| Paste into terminal | `Ctrl+Shift+V` | yes | `terminal.paste` |

### View

| Command | Default | Works in the terminal | Id |
|---|---|---|---|
| Run a command | `Ctrl+Shift+P` | yes | `view.commands` |
| Show or hide sidebar | `Ctrl+B` |  | `view.sidebar` |
| Focus file tree | `Ctrl+Shift+E` | yes | `view.focusFiles` |
| Show problems | `Ctrl+Shift+M` | yes | `view.problems` |
| Move focus to next area | `F6` | yes | `view.nextRegion` |
| Move focus to previous area | `Shift+F6` | yes | `view.previousRegion` |
| Focus menu bar | `F10` | yes | `view.focusMenu` |
| Tab key moves focus instead of indenting | `Ctrl+M` |  | `view.tabMovesFocus` |
| Toggle word wrap | `Alt+Z` |  | `view.wordWrap` |
| Switch color theme | none | yes | `view.nextTheme` |
| Zoom in | `Ctrl+=` | yes | `view.zoomIn` |
| Zoom out | `Ctrl+-` | yes | `view.zoomOut` |
| Reset zoom | `Ctrl+0` | yes | `view.zoomReset` |

### Settings

| Command | Default | Works in the terminal | Id |
|---|---|---|---|
| Open settings | `Ctrl+,` | yes | `settings.open` |
| Open settings.json | `Ctrl+Shift+,` | yes | `settings.openJson` |
| Keyboard shortcuts | `F1` | yes | `settings.shortcuts` |

## Build

Rust 1.95 or newer. On Debian or Ubuntu:

```bash
cargo build --release
```

```bash
packaging/linux/build-deb.sh target/release/farol
```

On Windows, build with `cargo build --release` and make the setup with NSIS using
`packaging/windows/farol.nsi` (the command is at the top of the file). `.github/workflows/build.yml` does both.

To publish a version, set it in `Cargo.toml`, write `release-notes/<version>.md`, push to `main`, and start the
Release workflow from the Actions tab. It tests, builds and publishes the packages.
`cargo test -- --ignored` also downloads and checks the real language servers.

## License

MIT. The bundled fonts are under the SIL Open Font License, in `assets/fonts/OFL.txt`.
