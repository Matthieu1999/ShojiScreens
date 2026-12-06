# <img src="assets/shojiscreens.png" alt="" width="40"> ShojiScreens

Lightweight native window zones for Windows, with Stream Deck support.

Windows 11 Snap layouts are fixed: halves, thirds, quarters. ShojiScreens lets you split
any monitor into the grid you want and place windows in it. It is a single small
executable with no runtime to install. Its interface is in English or French, following the
Windows display language.

## Install

Download `ShojiScreens-Setup-<version>.exe` from the
[releases](https://github.com/Matthieu1999/ShojiScreens/releases) and run it. Windows SmartScreen
may warn about an unknown publisher: the installer is not signed with a paid certificate. Choose
"More info", then "Run anyway". The installer:

- installs ShojiScreens for your account only, without administrator rights;
- adds it to the Start menu, so Windows search finds it;
- offers to start it with Windows (ticked by default), then starts it.

When ShojiScreens is already installed, the installer's first page says so and which version it
updates. It also warns before going back to an older version. Installing closes the running
ShojiScreens first. To uninstall, open Settings > Apps. Your settings file stays, in case you
install it again.

### Updates

Click **Check for updates** in the General tab. ShojiScreens never checks on its own.
- **Check:** it compares its version with the latest release on GitHub.
- **Install:** if a newer one exists, **Download and install** fetches its installer and the
  installer's signature. ShojiScreens starts the installer, with its usual steps, only if it is signed
  with the project's release key, whose public half is built into ShojiScreens. A release changed by
  anyone without that key is refused, even on GitHub.

## Discord

New versions of ShojiScreens are announced on the [OliMatthDev Discord server](https://discord.gg/UGNhaHZfGu).
Pick ShojiScreens in **Channels & Roles** to be pinged when one comes out. Bugs and ideas go in
ShojiScreens' **feedback** forum there.

## Snap bar

ShojiScreens stays in the notification area and uses almost no memory.

![The snap bar, showing four layouts with the center zone of the second one highlighted](docs/images/snap-bar.png)

1. Drag a window by its title bar to the top of a monitor. The snap bar shows that monitor's favorite layouts.
2. Hover a zone. It lights up, and a preview shows where the window will go.
   To cover several zones, hold Ctrl and hover a second zone of the same layout: one shape lights
   up over both, and any zone between them, and the window covers it all. Let go of Ctrl to go back
   to one zone.
3. Release the mouse to place the window there. Move away from the bar, or press Escape, to cancel.

Right-click the tray icon to pause ShojiScreens or quit it.

Windows has its own snap bar at the same place, drawn over the ShojiScreens one. ShojiScreens
notifies you when it is on.
- **Turning it off:** click the notification, or use the switch in the General tab.
- **Explorer restarts:** Windows only applies the change once Explorer restarts. ShojiScreens
  restarts it for you, so the taskbar disappears for a moment and File Explorer windows close.

## Keyboard

| Keys | Result |
| --- | --- |
| Win + Ctrl + Alt + 1 to 9 | the active window in that zone |
| Win + Ctrl + Alt + ← ↑ → ↓ | the active window in the zone beside it, then on the next monitor |

- The digits work on the top row and on the numeric keypad (with Num Lock on).
- Each monitor uses one layout for these keys, its first snap bar layout until you choose another
  one in Monitors, under "Layout used by keyboard shortcuts".
- The arrows go by position: in a 2 × 2 grid, → from zone 1 goes to zone 3. They skip empty space,
  go on to the monitor beside it, and never wrap around. For zone 10 and up, use the arrows.
- A small snap bar shows for a moment where the window went, with the zones numbered. When nothing
  moves, it says why, for example "4 columns has zones 1 to 4."
- Windows of apps running as administrator cannot be moved; the bar says so.
- Turn the keys off in General. If another app already uses one of them, General says which.
  Pausing ShojiScreens from the tray releases every key.

## Settings

There are three ways to open the settings: click the tray icon, run `shojiscreens settings`,
or launch ShojiScreens again from the Start menu while it runs.

![The Layouts tab: the layout list, and the editor showing a custom layout whose second zone is selected with space around its window, and whose last zone is empty space. Each window shows its size in pixels, and the panel below sets the space](docs/images/layout-editor.png)

- **Monitors**: your monitors as Windows arranges them, and the layouts of the snap bar, in order.
  - While keyboard shortcuts are on, the layout the keys use on the selected monitor, with its zone
    numbers, and "Change layout…" to choose another one.
  - All monitors share one list.
  - Tick "Use its own layouts on this monitor" to give a monitor a list of its own.
  - Each monitor's snap bar can also be turned off.
- **Layouts**: the built-in layouts and your own.
  - Create a grid of up to 8 × 8, or duplicate any layout.
  - In the editor, drag a line to resize the zones next to it. Each column's rows move on their own.
  - Lines stick to halves, thirds and quarters. Hold Alt while grabbing a line to place it freely.
  - Select a zone to split it into columns or rows, or to remove it.
  - Each layout keeps its own space around windows, under the editor: the same all around, or each
    screen edge on its own (the top only, for example) and the space between windows. Values are in
    pixels at 100 % display scale.
  - Select a zone, and the same panel sets that zone's own space, on top of the layout's;
    "Whole layout" goes back. "Make it empty space" keeps a zone free: no window goes there, and the
    snap bar does not offer it. Its lines are dragged like any other, so it can push the other zones
    aside by as much as you like.
  - The editor draws the layout on the selected monitor: the space at its edges, each zone's window
    inside it, and that window's size in pixels.
  - Built-in layouts keep their lines and zones, but their space and empty zones can be set too.
  - Changes are saved as you make them.
- **Presets**: see below.
- **General**: start with Windows, the Windows snap bar switch, the keyboard shortcuts switch, and
  About.
- **Help**: how each part of ShojiScreens works.

The settings window runs in its own process and uses no memory once closed.

## Presets

A preset puts several apps in their zones in one go. There are two ways to make one:

- "New preset" opens a dialog: name the preset, tick the monitors it uses and choose the grid of
  each. Nothing is created until you click Create. The preset then opens on its first monitor,
  ready for an app in each zone;
- "Capture my windows" opens a dialog with what it finds on each monitor: the layout whose zones
  hold the most windows, and the app of each of those zones. The windows in no zone are listed,
  with why (outside the zones, minimized or maximized). Click a zone to leave its app out, or
  turn a monitor off; "Capture again" reads the windows anew. Nothing is created until you click
  "Create the preset".

In the Presets tab, the map shows your monitors as Windows arranges them, and the panel beside
it shows what you select:

- click a monitor's name above it: the panel turns it on or off for the preset. Monitors the
  preset does not use keep their windows where they are;
- "Change layout…" gives the monitor another grid. The map shows it first, with what will change;
  nothing changes until you confirm. Each app keeps its zone when the new grid has it; the others
  fill its empty zones, and any left over are kept aside, not deleted;
- click a zone, then pick its app: an app with an open window, a program of your other presets,
  or any program with "Browse for a program…". A zone holds one window. Two zones can hold the
  same app: each takes another of its windows;
- optionally, give a few words of the window title to tell two windows of the same app apart;
- tick "Start it if it isn't open" to start the app when it is closed. Otherwise a closed app is
  skipped.

Click the preset's name to rename it: Enter or a click elsewhere saves the name, Escape keeps the
old one. Above the map, Activate says what it will do before you click it.

Under "Activate it from", in the preset's panel:

- **Keyboard shortcut**: click Set, then press the keys, or Escape to cancel. The keys need Alt or
  Win. A key that types a character with AltGr on one of your keyboard layouts is refused (on
  AZERTY, Ctrl + Alt + 3 types #), and so are the keys that place windows and another preset's
  keys. If another app already uses the keys, they are saved but do nothing until it lets go.
- **Desktop shortcut**: Create puts a shortcut named after the preset on your desktop. Right-click
  it to pin it to Start or the taskbar. It keeps working when the preset is renamed; Remove deletes
  it.
- **Command line**: Copy command copies `shojiscreens preset --id <id>`.

Activate a preset with "Activate", its keyboard shortcut, its desktop shortcut, from the Presets
item of the tray menu (which shows each preset's keyboard shortcut), or with
`shojiscreens preset "<name>"`. Open windows are taken most recently used first, one per zone.
Launched apps are placed as soon as their window appears, within 15 seconds. A monitor that is
not connected is skipped.

Presets saved by versions before 0.4 are converted when they are read: each monitor takes the
layout of its first app, and an app whose zone is taken moves to a free zone.

## Command line

```
shojiscreens snap <layout> <zone> [--monitor <n>] [--app <exe> [--launch]]
shojiscreens preset <name>
shojiscreens preset --id <id>
shojiscreens list [--json]
shojiscreens settings
shojiscreens quit
```

`quit` closes the background app and the settings window, and waits until they exit.

`snap` moves a window to a zone of a layout, on the window's monitor or on monitor `<n>`.
Zones fill the work area: the monitor minus the taskbar, minus the layout's space around windows.
A zone that is empty space cannot be a target. The window is the foreground one,
or with `--app` the most recently used window of that app (an executable name such as
`chrome.exe`, or a path). `--launch` starts the app if it has no window.

- `<layout>`: a layout id. `list` shows the monitors with their numbers, the layouts with their ids,
  and the presets.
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
| `shojiscreens snap wide-center 1 --app chrome.exe --launch` | Chrome in the left column, started if needed |
| `shojiscreens preset "Morning"` | every app of the Morning preset in its zone |

`preset` exits with an error listing what it could not place, for example an app that did not
start in time. Started by a keyboard or desktop shortcut, where there is no console, it shows them
in a notification instead. `preset --id <id>` finds the preset by its id, which a rename does not
change: Copy command and desktop shortcuts use it, and `list` shows it (`list --json` under
`preset_ids`, by name). One preset is activated at
a time.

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
unless it has its own `split`. A zone can also have `"empty": true`, and a `space` of its own, written
like the layout's `spacing` below.

The snap bar's layouts are in the same file.
- `favorites` is the list all monitors share. By default it holds `columns-2`, `wide-center`,
  `columns-4` and `grid-2x2`.
- A monitor gets its own list with `own_favorites`, by monitor id (from `shojiscreens list --json`).

```json
{
  "favorites": ["wide-center", "main-and-side", "grid-3x2"],
  "monitors": {
    "<monitor id>": { "own_favorites": true, "favorites": ["rows-2"], "snap_bar": true, "keyboard_layout": "grid-2x2" }
  }
}
```

`keyboard` turns the keys that place windows on or off; it is on when missing. A monitor's
`keyboard_layout` is the layout they use there, its first snap bar layout when missing. Each preset
has an `id` of 8 hexadecimal digits, given when missing, and an optional `shortcut` such as
`"Ctrl+Alt+M"`, `"Win+Alt+Num1"` or `"Alt+Shift+F9"`.

A layout's space around windows is its `spacing`, in pixels at 100 % display scale. With
`all_around`, `all` applies to the screen edges and between windows; otherwise `top`, `right`,
`bottom`, `left` and `between` apply. What is set on a built-in layout is kept in `builtin_layouts`,
by layout id: its `spacing`, and its `zones` by number.

```json
{
  "layouts": [
    {
      "id": "main-and-side",
      "name": "Main and side",
      "root": { "dir": "columns", "parts": [{ "size": 2 }, { "size": 1, "empty": true }] },
      "spacing": { "all_around": false, "top": 40, "right": 0, "bottom": 0, "left": 0, "between": 12 }
    }
  ],
  "builtin_layouts": {
    "wide-center": { "spacing": { "all_around": true, "all": 16 }, "zones": { "2": { "space": { "all": 40 } } } }
  }
}
```

## Roadmap

The 1.0 release, then a Stream Deck plugin: see [docs/ROADMAP.md](docs/ROADMAP.md).

## Development

Requires [Rust](https://rustup.rs) (MSVC toolchain), [gitleaks](https://github.com/gitleaks/gitleaks),
[cargo-audit](https://github.com/rustsec/rustsec/tree/main/cargo-audit) (`cargo install cargo-audit --locked`)
and [Inno Setup 6](https://jrsoftware.org/isinfo.php) for the installer.

```
cargo build --release
iscc installer\shojiscreens.iss
```

The executable is `target\release\shojiscreens.exe`, and the installer is in `target\installer`.
The pre-push hook builds both before every push. GitHub builds them only on demand (Actions > CI > Run workflow).

- **Icon:** `assets\make-icon.ps1` draws it at every size and writes `assets\shojiscreens.ico`
  and `.png`.
- **Translations:**
  - The French strings of the settings window are in `translations\fr\LC_MESSAGES\shojiscreens.po`.
  - The tray menu's strings are in `src\i18n.rs`.
  - `SHOJISCREENS_LANGUAGE=fr` or `en` overrides the Windows display language.
- **Updates:**
  - In debug builds, `SHOJISCREENS_UPDATE_URL` replaces the GitHub releases address, to test
    updates against a local server. It then also allows `http` addresses. Published builds ignore it.
  - Releases must attach `ShojiScreens-Setup-<version>.exe`, which is the file the update looks for.
- **Version:** set it only in `Cargo.toml`. The executable and the installer take it from there.
- **Releases:** see [Publishing a release](#publishing-a-release).

Enable the git hooks once per clone:

```
git config core.hooksPath .githooks
```

- `pre-commit` blocks commits that contain secrets.
- `commit-msg` blocks co-author trailers and generated-with lines.
- `pre-push` runs the whole CI before anything is pushed: formatting, lints, tests, a secret scan of the
  history, a check of the dependencies against the RustSec advisories, the release build and the
  installer. A known vulnerability or unsound code in a dependency blocks the push; crates that are
  only unmaintained are counted. It tests the working tree, so it requires a clean one,
  and only pushes of the current commit.
- `reference-transaction` then marks the pushed commit as passed on GitHub, with the `local-ci` status
  that pull requests require. It needs the GitHub CLI (`gh`), signed in. GitHub does not run the CI on
  pull requests, nor after a merge.
- A pull request merges only when it is up to date with `main`, so `main` holds what the hook tested.
  After another merge, merge `main` into the branch locally and push again. GitHub's "Update branch"
  button makes a commit that no hook tested, so it gets no `local-ci` status.

## Publishing a release

Installers are signed with the project's release key: an ECDSA P-256 key, free, made and kept by
the owner. The app embeds its public half, `installer\release-key.pub`, and installs an update only
if its installer carries a valid signature. No paid code signing certificate is involved, so
Windows SmartScreen still warns on a first install from the browser.

Once, create the key, outside the repository, and keep a copy of the file and its password
somewhere safe:

```
.\scripts\new-release-key.ps1 -Pfx D:\keys\shojiscreens-release.pfx
```

Whoever has that file and its password can sign updates. Without it, installed versions can no
longer update themselves: a new key means one update downloaded by hand.

Then, for each release, raise the version in `Cargo.toml` and merge. From an up-to-date `main`,
with the notes in a Markdown file outside the repository:

```
powershell -ExecutionPolicy Bypass -File .\scripts\release.ps1 -Pfx D:\keys\shojiscreens-release.pfx -Notes D:\notes\notes.md
```

The same script, with the same steps, publishes Corelume and deskfolds releases. It builds the
release without the paths of your PC and stops if the exe still holds one. It builds the installer
and signs it (`scripts\sign-release.ps1`). Then, on GitHub, it tags `v<version>`, publishes the
release with `ShojiScreens-Setup-<version>.exe` and `ShojiScreens-Setup-<version>.exe.sig`, the
names the app looks for, and keeps the released commit as the branch `release/<version>`. Nothing
is pushed from your PC: the commit already passed the pre-push checks on its way to `main`.
`-DryRun` builds, checks and signs without publishing.

## License

[MIT](LICENSE)
