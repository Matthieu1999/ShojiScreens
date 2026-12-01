# ShojiScreens

Lightweight native window zones for Windows, with Stream Deck support.

Windows 11 Snap layouts are fixed: halves, thirds, quarters. ShojiScreens lets you split
any monitor into the grid you want and place windows in it. It is a single small
executable with no runtime to install.

## Snap bar

Run `shojiscreens` without arguments. It stays in the notification area and uses almost no memory.

1. Drag a window by its title bar to the top of a monitor. The snap bar shows that monitor's favorite layouts.
2. Hover a zone. It lights up, and a preview shows where the window will go.
3. Release the mouse to place the window there. Move away from the bar, or press Escape, to cancel.

Right-click the tray icon to pause ShojiScreens or quit it.

Windows has its own snap bar at the same place. ShojiScreens notifies you when it is on.
Turn it off in Settings > System > Multitasking > Snap windows:
"Show snap layouts when I drag a window to the top of my screen".

## Settings

There are three ways to open the settings: click the tray icon, run `shojiscreens settings`,
or launch `shojiscreens` again while it runs.

- **Monitors**: your monitors as Windows arranges them. For each one, turn its snap bar on or off,
  and choose its favorite layouts and their order.
- **Layouts**: the built-in layouts and your own.
  - Create a grid of up to 8 × 8, or duplicate any layout.
  - In the editor, drag a line to resize the zones next to it. Each column's rows move on their own.
  - Lines stick to halves, thirds and quarters. Hold Alt while grabbing a line to place it freely.
  - Select a zone to split it into columns or rows, or to remove it.
  - Changes are saved as you make them.
- **General**: start with Windows, the Windows snap bar status, and About.

The settings window runs in its own process and uses no memory once closed.

## Command line

```
shojiscreens snap <layout> <zone> [--monitor <n>]
shojiscreens list [--json]
shojiscreens settings
```

`snap` moves the foreground window to a zone of a layout, on the window's monitor or on
monitor `<n>`. Zones fill the work area: the monitor minus the taskbar.

- `<layout>`: a layout id. `list` shows the monitors with their numbers and the layouts with their ids.
- `<zone>`: a zone number, or a span `A-B` covering zones A to B. Zones are numbered part by part:
  columns left to right, and inside a column, top to bottom. A 2 × 2 grid is 1 top left,
  2 bottom left, 3 top right and 4 bottom right.

| Command | Result |
| --- | --- |
| `shojiscreens snap wide-center 2` | wide center column |
| `shojiscreens snap columns-3 3` | right third |
| `shojiscreens snap grid-2x2 2` | bottom-left quarter |
| `shojiscreens snap grid-2x2 3-4` | right half |
| `shojiscreens snap columns-4 2-3 --monitor 2` | center half of monitor 2 |

ShojiScreens is a Windows app, so PowerShell does not wait for it. To read its output, pipe it:
`shojiscreens list | Out-Host`.

The settings window writes `%APPDATA%\ShojiScreens\settings.json`, which can also be edited by hand:

```json
{
  "layouts": [
    {
      "id": "main-and-side",
      "name": "Main and side",
      "root": {
        "dir": "columns",
        "parts": [
          { "size": 2 },
          { "size": 1, "split": { "dir": "rows", "parts": [{ "size": 2 }, { "size": 1 }] } }
        ]
      }
    }
  ]
}
```

A layout splits the monitor into `columns` or `rows`. Each part has a relative `size`, and is a zone
unless it has its own `split`.

Each monitor's snap bar is set in the same file, by monitor id (from `shojiscreens list --json`).
A monitor without settings shows `columns-2`, `wide-center`, `columns-4` and `grid-2x2`.

```json
{
  "monitors": {
    "<monitor id>": { "favorites": ["wide-center", "main-and-side", "grid-3x2"], "snap_bar": true }
  }
}
```

## Roadmap

Snap bar, layout editor, presets, then Stream Deck: see [docs/ROADMAP.md](docs/ROADMAP.md).

## Development

Requires [Rust](https://rustup.rs) (MSVC toolchain) and [gitleaks](https://github.com/gitleaks/gitleaks).

```
cargo build --release
```

The executable is `target/release/shojiscreens.exe`.

Enable the git hooks once per clone:

```
git config core.hooksPath .githooks
```

- `pre-commit` blocks commits that contain secrets.
- `commit-msg` blocks co-author trailers and generated-with lines.
- `pre-push` runs formatting, lints, tests and a secret scan of the history, like CI.

## License

[MIT](LICENSE)
