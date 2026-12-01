# ShojiScreens

Lightweight native window zones for Windows, with Stream Deck support.

Windows 11 Snap layouts are fixed: halves, thirds, quarters. ShojiScreens lets you split
any monitor into the grid you want and place windows in it. It is a single small
executable with no runtime to install.

## Usage

```
shojiscreens snap <grid> <zone>
```

Moves the foreground window to a zone of its monitor's work area (the screen minus the taskbar).

- `<grid>`: column weights, optionally followed by `x` and row weights.
  `1,2,1` is three columns with a center twice as wide; `1,1x1,1` is two by two.
- `<zone>`: a cell number, counted left to right then top to bottom, or a span `A-B`
  covering every cell between A and B.

| Command | Result |
| --- | --- |
| `shojiscreens snap 1,2,1 2` | wide center column |
| `shojiscreens snap 1,1,1 3` | right third |
| `shojiscreens snap 1,1x1,1 3` | bottom-left quarter |
| `shojiscreens snap 1,1x1,1 2-4` | right half |
| `shojiscreens snap 1,1,1,1 2-3` | center half |

## Roadmap

- Drag a window while holding Shift to see the zones and drop it into one.
- Named layouts per monitor in a configuration file.
- Stream Deck plugin with one action per zone.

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
