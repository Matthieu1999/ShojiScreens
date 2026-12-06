# Roadmap

ShojiScreens lets you split each monitor into the layouts you choose and place windows in them,
by dragging, from presets, and later from a Stream Deck. Windows 11 only.

## Principles

- **Light and native.** One small executable, no runtime to install, nearly nothing running in the background.
- **The user decides.** Any layout works on any monitor. A 4 × 4 grid on a laptop is the user's call, not ours.
- **Nothing confusing.** Few concepts, the same words everywhere, a live preview before anything moves,
  and changes apply as soon as they are made.

## Concepts

These words are used in the interface, the documentation and the code.

| Term | Meaning |
| --- | --- |
| Monitor | A physical screen. Recognised across reboots and reconnections. |
| Layout | A division of a monitor into zones. Defined in proportions, so it fits any monitor. |
| Zone | One area of a layout. Zones are numbered part by part: columns left to right, and inside a column, top to bottom. |
| Divider | A line between zones. Dragged in the layout editor. |
| Spacing | Space kept free around windows, in pixels at 100 % display scale: the same all around, or each screen edge and the space between windows on their own. Each layout has its own, and a zone can add its own. |
| Empty space | A zone no window goes to. The snap bar does not offer it, and presets give it no app. |
| Favorite layouts | The layouts the snap bar shows, in the user's order. All monitors share one list, unless a monitor has a list of its own. |
| Snap bar | The bar that appears at the top of a monitor while a window is dragged there. |
| Preset | A saved arrangement: which app goes in which zone of which monitor. |
| Keyboard shortcut | Keys that place the active window (Win + Ctrl + Alt + 1 to 9 and the arrows), or that a user gives a preset. Never just "shortcut": in French, "raccourci" also means a desktop shortcut. |
| Layout used by keyboard shortcuts | The layout whose zones the keys use on a monitor: its first snap bar layout, unless one is chosen in Monitors. |
| Desktop shortcut | A file on the desktop that activates a preset, by its id. |

## Decisions

| Decision | Why |
| --- | --- |
| Windows 11 only | Windows 10 support ended in October 2025, and the snap bar is a Windows 11 feature. |
| Rust and the `windows` crate, one executable | Native, no runtime. Without arguments it runs the background app; with arguments it is the command line. It is built as a GUI program so that launching it never flashes a console window. |
| Settings window in [Slint](https://slint.dev) | Native rendering, Rust only, small. Its free license requires the Slint attribution in the About page. |
| Layouts are split trees | A monitor is split into columns or rows, and each part can be split again independently. Moving a divider moves only that divider, zones never overlap or leave gaps, and every Windows layout fits this model. |
| No layout is restricted by monitor size | The user chooses. |
| Our snap bar replaces the Windows one | The owner asked for a switch in ShojiScreens itself. It writes the value Windows Settings uses (`EnableSnapBar`). Explorer only reads that value when it starts, so the switch offers to restart Explorer through the Restart Manager. This is the only Windows setting ShojiScreens changes, and only on the user's action. |
| Snap bar thumbnails are at most 16:9 | At full proportions, an ultrawide monitor gives thin, stretched thumbnails. Portrait monitors keep portrait thumbnails. |
| Presets: "Launch if not running" per app | One checkbox covers both "place open windows" and "open and place". |
| Settings in `%APPDATA%\ShojiScreens\settings.json` | Shared by the background app, the settings window and the command line. Easy to back up. |
| A per-user installer built with [Inno Setup](https://jrsoftware.org/isinfo.php) | No administrator rights needed. It gives a Start menu entry, which is how Windows search finds apps, and an uninstaller in Settings > Apps. |
| Publishing a release is its own milestone | The owner decides when a version goes public, with `scripts/release.ps1`. |
| Updates are checked only on request | "Check for updates" asks GitHub's public releases, and the user chooses to install. Nothing contacts the network on its own. |
| Updates are signed with the project's own key | The installer runs only if it is signed with the release key whose public half is built into the app, so a release changed on GitHub by anyone else is refused. The key is free and kept by the owner. No paid code signing certificate: SmartScreen warns on a first install from the browser. |
| Every testable delivery raises the version | The owner can tell which build is installed. 1.0.0 is kept for the first release. |
| Stream Deck in version 2 | The command line is already usable from any deck or macro tool. |
| Spacing belongs to the layout | Set in one place, the layout editor, for the whole layout or one zone (owner's choice, 2026-12-06). It works on built-in layouts too: their lines and zones stay fixed, and what is set on them is kept apart in the settings. |
| The keys are fixed: Win + Ctrl + Alt | Windows reads AltGr as Ctrl + Alt, so Ctrl + Alt + digit would stop AZERTY users from typing # { [. With Win, the top-row digits are safe too, so laptops without a numeric keypad have them. On by default, as nothing else uses them; one switch turns them off (owner's choice after three specialists' review, 2026-12-06). |
| The keys use one layout per monitor, chosen in Monitors | Reordering the snap bar for looks must not change what the keys do. Only the settings window writes the settings file, so there is no "next layout" key, which the background app would have to save. |
| Arrows go by geometry | The zone beside the window in that direction, nearest first, then the one overlapping it most; then the next monitor. Never by zone number, which goes column by column. |
| Spans from the snap bar with Ctrl | Thumbnail zones are 20 to 60 pixels wide: a band near a line would flash spans on every move. |
| Presets have a stable id | Desktop shortcuts and `preset --id` keep working after a rename, and an id needs no quoting in a shell. |
| The shortcut recorder reads keys with a hook of the settings window's thread only | Slint tells neither the numeric keypad from the top row nor AltGr from Ctrl + Alt. A global keyboard hook would see every key typed anywhere; this one sees only keys sent to the settings window, while recording. The background app lets go of its keys meanwhile, and takes them back after 15 seconds at most. |
| Spacing is taken inside the zones | Layouts stay proportions, and dividers move zones exactly as before; the space is taken off when a window is placed. A zone keeps its number when it becomes empty space, so presets and commands still point to the same zones. Spacing never makes a window smaller than 120 × 80 pixels, or than its zone. |

## Built-in layouts

The lines and zones of built-in layouts are fixed, but any of them can be duplicated and edited.
Their space around windows and their empty zones can be set.

- 2 columns
- 2 columns, two thirds and one third
- 3 columns
- 3 columns, wide center (1 : 2 : 1)
- 4 columns
- Half and two stacked quarters
- 2 × 2, 3 × 2 and 4 × 2 grids
- 2 rows and 3 rows, for portrait monitors

## Milestones

Each milestone ends with something usable, and each item is one pull request or a few.

### M0: Foundation (done)

- `snap <grid> <zone>` on the foreground window, accurate to the pixel at any display scale.
- Repository rules: hooks, CI, gitleaks.

### M1: Layout engine and monitors (done)

- Split-tree layouts, the built-in layouts, and the settings file.
- Monitor detection with stable identity. A disconnected monitor keeps its settings for when it returns.
- Command line: `snap <layout> <zone> [--monitor <n>]`, where `<zone>` can be a span `A-B`.
  `list` prints the monitors and layouts, as text or `--json`.

### M2: Background app and snap bar (done)

- Tray icon with Settings, Presets, Pause and Quit. Single instance. Optional start with Windows.
- While a window is dragged to the top of a monitor, the snap bar shows that monitor's favorite layouts.
  Hovering a zone previews it at full size on the monitor. Releasing places the window there;
  moving away cancels.
- When the Windows bar is still on, a notice explains the conflict and opens
  Settings > System > Multitasking.

### M3: Settings window (done)

- **Monitors**: the monitors drawn as Windows arranges them. Selecting one sets its favorite layouts
  (add, remove, reorder) and turns its snap bar on or off.
- **Layouts**: the library of built-in and custom layouts. "New layout" starts from a built-in layout
  or from N columns × M rows. The editor shows the layout at the monitor's proportions. Any divider
  can be dragged, any zone can be split into columns or rows, and any split can be removed.
  Dividers stick to common fractions (½, ⅓, ¼) unless Alt is held.
- **General**: start with Windows, the Windows snap bar notice, About (version, license, Slint attribution).
- Every interface string is translatable from the start.

### M4: Presets (done, reworked in 0.4)

- A preset is a name and, for each monitor it uses, a layout and the app of each zone. Monitors it
  does not use are left alone. An app is chosen from open windows, from the other presets or from
  an `.exe` (Microsoft Store apps included), with an optional window title filter and "Start it if
  it isn't open".
- One window per zone (custom layouts are there for other shapes). Two zones can hold the same
  app: each takes another of its windows, the most recently used first.
- The settings show the monitors as arranged in Windows; a zone is clicked to choose its app.
  A monitor's grid changes only through "Change layout…": the new grid is previewed on the map
  with what will change, and kept once confirmed. Apps keep their zone when the new grid has it,
  fill its empty zones otherwise, and are kept aside, not deleted, when no zone is left
  (owner's choice, 2026-12-04: no arrows that could undo a preset by accident).
- "New preset" and "Capture my windows" open a dialog, and nothing is created until it is
  confirmed (owner's choice, 2026-12-04). New preset: the name, the monitors used and the grid of
  each; apps are placed afterwards on the page. Capture: what was found on each monitor, with the
  windows in no zone and why; a zone's app or a whole monitor can be left out, and the capture
  run again.
- Activate from the tray, the settings window, or `preset "<name>"` on the command line.
- A disconnected monitor stays in the preset, shown as such, and is skipped on activation.
- Presets of the 0.3 format (one entry per app, each with its own layout and zone or span) are
  converted on reading, without losing an app.
- A launched app is placed as soon as its window appears, with a 15-second limit.
- `snap` also accepts `--app <exe>` and `--launch`, to target a specific app like the
  Elgato Window Mover actions do.

### M5: Installer and finish

- **Installer**:
  - installs for the current user in `%LOCALAPPDATA%\Programs\ShojiScreens`, without administrator rights;
  - adds a Start menu entry, so Windows search finds ShojiScreens, and an uninstaller in Settings > Apps;
  - offers "Start ShojiScreens with Windows", ticked by default. It is the same setting as the switch in
    the settings window;
  - starts ShojiScreens at the end;
  - an update closes the running app first;
  - uninstalling closes the app and removes the startup entry, and keeps the user's settings file.
- An application icon, and the app's name and version in the executable.
- French translation of the whole interface, tray menu and notification included, chosen from the
  Windows display language.
- CI builds the installer for every pull request, as a downloadable build artifact. Nothing is published.
- README with screenshots of the layout editor and the snap bar.

### M6: Signed updates (done)

- Code signing decided: the project's own release key (ECDSA P-256), free, rather than a paid
  certificate. SmartScreen keeps warning on a first install from the browser.
- `scripts/new-release-key.ps1` makes the key once. The private key stays in a password-protected
  file the owner keeps outside the repository; the public key is `installer/release-key.pub`.
- `scripts/release.ps1` builds, signs and publishes a release: tag `v<version>`, with
  `ShojiScreens-Setup-<version>.exe` and its signature `ShojiScreens-Setup-<version>.exe.sig`.
- "Check for updates" installs only an installer signed with that key. A release without a
  signature is offered as a page to open, not installed.
- Security review of 0.4: its findings are fixed in 0.4.1 (pull request #23).

### M6b: Spacing and empty space (0.8, from user feedback, 2026-12-05)

- Each layout keeps space free around windows: one value all around, or each screen edge and the
  space between windows on their own. Set under the layout editor, built-in layouts included.
- In the same panel, a selected zone gets space of its own around its windows, all around or on
  chosen sides, or is made empty space. Lines are dragged as before; split and merged zones keep
  these settings. The last zone that takes windows cannot be emptied or removed.
- The editor draws the layout on the selected monitor: the space at its edges, each zone's window
  and its size in pixels.
- The snap bar outlines empty space and does not offer it, and its preview shows where the window
  goes with the spacing. Presets, Capture my windows and `snap` use the same spacing.

### M6c: Keyboard shortcuts (0.9, 2026-12-06)

- Win + Ctrl + Alt + 1 to 9 (top row and numeric keypad) places the active window in a zone of its
  monitor's keyboard layout; Win + Ctrl + Alt + arrows move it to the zone beside it, then on to
  the next monitor. A mini snap bar shows where it went, or why nothing moved, and screen readers
  hear it. A switch in General; the layout per monitor in Monitors.
- In the snap bar, Ctrl spans two zones of a layout and those between them, as `snap A-B` does.
- Presets: "Activate it from" in the preset panel, with a recorded keyboard shortcut, a desktop
  shortcut (its own taskbar identity, so pinned presets stay apart) and Copy command, which now
  copies `preset --id <id>`. The tray menu shows each preset's keys. A preset started without a
  console reports its problems as a notification, and one preset is activated at a time.
- Designed with three specialists (Windows platform, interaction, UI) and an interactive mockup
  the owner tested first.

### M7: Release 1.0

- Set the version to 1.0.0 and publish it with `scripts/release.ps1`.

### M8: Stream Deck (version 2)

- Elgato plugin with two actions: "Snap to zone" (foreground window or a chosen app,
  optionally launched) and "Activate preset". Its settings list monitors, layouts and presets
  through `list --json`.
- Other decks and macro tools (Loupedeck, Touch Portal, AutoHotkey, shortcuts) use the command line.

## Not planned

These are left out until someone asks for them:

- Spanning zones from the keyboard (Win + Ctrl + Alt + Shift is the Office key).
- A key that switches a monitor's layout.
- Cycling through the windows of a zone.
- A full-screen zone overlay while holding Shift during a drag.
- Free-form or overlapping zones.
- Awareness of virtual desktops.
- Re-applying presets when a monitor is reconnected.

## Known limits

- Windows of apps running as administrator can only be moved if ShojiScreens also runs as administrator.
  This is a Windows security rule.
- Fixed-size windows are refused, and some apps enforce a minimum size that can exceed a small zone.
