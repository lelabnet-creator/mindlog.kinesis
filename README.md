# Kinesis

[Version française](README.fr.md)

[![License: GPL v3+](https://img.shields.io/badge/license-GPL--3.0--or--later-blue)](LICENSE)
![Rust 1.99+](https://img.shields.io/badge/Rust-1.99%2B-dea584)
![Wayland](https://img.shields.io/badge/Wayland-compositor-73edc2)

**Move through your workspace.** Kinesis is a spatial Wayland compositor in
Rust: your screen becomes a window onto a much larger plane. You do not switch
desktops, you travel between them.

![Kinesis at 75 %: a virtual screen with three tiled windows in the middle, its neighbors on the edges of the view](docs/images/plane.png)

> **Early software.** Kinesis runs in a window, as a full session in a virtual
> machine, and since January 2027 as a real session on its author's computer
> (NVIDIA). One computer is not a validation, and there is no published package.
> Try it, do not move in.

[The idea](#the-idea) · [Layouts](#layouts-and-islands) · [kinesis_desktop](#kinesis-and-kinesis_desktop) · [Smithay](#kinesis-and-smithay) · [Hyprland](#compatible-with-hyprland) · [Try it](#try-it) · [Status](#status)

## The idea

On a usual desktop, windows pile up and workspaces are numbers. In Kinesis,
each activity has a **place**: code in the center, documentation on the left,
monitoring above. You find an application because you remember where it is.

- **Virtual screens have a fixed position** on an unbounded plane, and never
  move on their own. Automatic tiling only happens inside a screen.
- **The view is a camera.** It glides freely, then snaps to the nearest screen.
- **Zoom out and the picture changes.** From 150 % down to 10 %, window text
  gives way to titles, then to a map of everything.
- **The atlas** (`Alt + A` in the sandbox) shows every screen at once, in live
  thumbnails. Drag a window from one to another.
- **Each monitor has its own universe:** a row, a grid, an endless plane, or a
  globe you can walk around, with its own number of screens counted from 1:
  `hl.workspace_rule({ workspace = "m[DP-1]", universe = "globe", workspaces = 6 })`.
  On the endless plane there are no screens left: windows float, the view goes
  anywhere, and numbers are places to come back to.
- **Motion is one setting:** calm, lively or cinema. Typing never waits for an
  animation, and a window at rest is perfectly sharp.

![The atlas: three virtual screens and their windows, among the free places of the plane](docs/images/atlas.png)

![The atlas of a globe: the screens wrap around a ball, the active one in front](docs/images/globe.png)

## Layouts and islands

Five layouts: `dwindle`, `master`, scrolling, monocle, and the free plane. Each
screen has its own (`Alt + Ctrl + L` for the next one), and finds every layout
again as it left it.

- **Tiles respect their windows.** As long as there is room, none gets
  smaller than the minimum its program asks for. When the sharing changes, they
  change size together, in the same image.
- **On the free plane, windows snap** to each other, to the view or to a grid.
  Guides show what they line up with, and a held `Ctrl` silences the magnet.
- **An island is a named, colored group of windows** (`Alt + I`). It moves as
  one, by its name, and can tile its windows with a layout of its own. Saved,
  it comes back later with its windows.
- **A small map of the plane** (`Alt + N`) shows what is out of view; a click
  takes you there.

![The free plane: two islands, "code" tiled as master and "docs"; the map in the corner shows a third one, out of view](docs/images/islands.png)

Everything a layout can be asked is in
[docs/DISPOSITIONS.md](docs/DISPOSITIONS.md) (in French).

## Kinesis and kinesis_desktop

**kinesis_desktop** is a complete desktop in Rust: bar, dock, launcher, widgets,
notifications, settings, login and lock screens, portals. It is the new name of
**hyprdesk**: hyprdesk was the version that depends on Hyprland, kinesis_desktop
is the one free of it. The two sister projects split the work:

| | Role |
|---|---|
| **Kinesis** | The compositor: windows, screens, input, rendering, animation |
| **kinesis_desktop** | The desktop: everything you see and click around your windows |

| | hyprdesk (before) | kinesis_desktop (now) |
|---|---|---|
| Compositor | Hyprland, installed separately | Kinesis, in the same package |
| Needs Hyprland | Yes | No |
| Settings | Lua files | `~/.config/kinesis/kinesis.db` |

In a virtual machine with Hyprland's programs removed, the login screen runs on
Kinesis, accepts a password and opens the desktop.

![The desktop's login screen running on Kinesis, in a virtual machine without Hyprland](docs/images/login-hyprdesk.png)

<sub>Taken on 27 December 2026, before the new name.</sub>

The code is still in the [hyprdesk repository](https://github.com/jacquesh82/hyprdesk),
under its earlier name. The releases published so far, up to 0.5.2, are
hyprdesk, for Hyprland; kinesis_desktop joins them with 0.6.0. Until then, that
repository's `scripts/install_nightly_build.sh` builds it, Kinesis included.

## Kinesis and Smithay

Kinesis is built on [Smithay](https://github.com/Smithay/smithay), the Rust
library of building blocks for Wayland compositors. Smithay is not a
compositor, and Kinesis would not exist without it.

| From Smithay | Added by Kinesis |
|---|---|
| Wayland protocol handling, surfaces, popups, seats | The plane, the camera, virtual screens, navigation |
| DRM/KMS and EGL backends, the GLES renderer, damage tracking | The wgpu renderer, layouts, groups, decorations, blur, shaders, semantic zoom, atlas |
| The XWayland window manager base | Lua configuration, settings database, IPC, `hyprctl` |
| | Protocols Smithay does not serve, written by hand |

Smithay is pinned to a commit of its main branch. Kinesis also replaces two C
libraries with Rust: the `xkbcommon` crate is reimplemented on
[kbvm](https://github.com/mahkoh/kbvm), and input devices are read through
`evdev`. **No C, C++ or assembly is compiled or linked**, and
`cargo xtask purity` checks it; only the system's graphics drivers are loaded
at run time.

GLES draws by default. A second renderer, on
[wgpu](https://github.com/gfx-rs/wgpu) and Vulkan, draws the same image:
`kinesis.config({ render = { backend = "wgpu" } })`, read when the session
starts. It has not driven a real screen yet; the figures are in
[docs/WGPU.md](docs/WGPU.md) (in French).

## Compatible with Hyprland

Kinesis is its own implementation and does not need Hyprland installed; the few
names and texts it borrows are in [CREDITS.md](CREDITS.md). Compatibility is measured, not assumed: the same scenario is played on an
isolated Hyprland 0.57.2 and on Kinesis, and the answers are compared. Known
gaps are listed one by one in [docs/PARITE.md](docs/PARITE.md) (in French).

```sh
kinesis check ~/.config/hypr/hyprland.lua   # what works, what is refused
```

## Try it

You need Rust 1.99 or later, `bubblewrap`, `kitty`, and a running Wayland
session.

```sh
git clone https://github.com/lelabnet-creator/mindlog.kinesis
cd mindlog.kinesis
cargo xtask sandbox      # Kinesis in a window, isolated from your session
cargo xtask demo         # plays the guided test book, scene by scene
cargo xtask vm           # Kinesis alone on the screen of a virtual machine (QEMU)
```

In the sandbox: `Alt` + arrows moves between windows then screens,
`Alt` + `Enter` opens a terminal, `Alt` + `Q` closes the window, `Alt` + `A`
opens the atlas, `Alt` + `Home` goes back to the start.

The sandbox reads one commented file, [kinesis.lua](kinesis.lua), applied as
soon as it is saved. Everywhere else, the configuration lives in a single
database, `~/.config/kinesis/kinesis.db`, and `kinesis lua` puts your Lua there:

```sh
kinesis lua inject ~/.config/hypr/hyprland.lua   # this file and its modules
kinesis lua edit                                 # opens it in your editor
kinesis lua undo                                 # back to the one before
```

A faulty configuration is refused, with its file and line, and changes nothing.

Settings, shortcuts, screens and rules can also be declared without any Lua.
They are laid over it, several at once if needed: all of them, or none.

```sh
kinesis config set setting windows.border 4
kinesis config set bind "SUPER + T" '{"action": {"hl.dsp.exec_cmd": "kitty"}}'
kinesis config set monitor DP-1 '{"mode": "2560x1440@144", "scale": 1.25}'
kinesis config set window_rule calc '{"match": {"class": "calc"}, "float": true}'
kinesis config forget monitor DP-1               # the Lua has the word again
kinesis config list > mine.json                  # and later: kinesis config apply mine.json
kinesis config undo                              # takes the last change back
```

A wrong screen setting may leave you in the dark. With `--confirm-within 15`, what
was before comes back by itself unless you type `kinesis config confirm` in time.

What moves is written in Lua, one named procedure per function. A key, an event
or another procedure calls it by its name:

```sh
echo 'return function(n) hl.dispatch(hl.dsp.focus({ workspace = n })) end' > go.lua
kinesis proc create go go.lua --description "Goes to a workspace"
kinesis config set bind "SUPER + F2" '{"action": {"proc.go": 2}}'
kinesis proc list                                # and what calls each one
kinesis proc edit go                             # changed for all of them at once
kinesis proc history go                          # and: kinesis proc restore go BATCH
```

A procedure that is still called does not leave, and none is written over unless
you say so.

The kinds are `setting`, `bind`, `monitor`, `window_rule`, `layer_rule`,
`workspace_rule`, `device`, `gesture`, `env` and `exec`. Except for the settings,
which are those of [kinesis.lua](kinesis.lua), the values take the fields of the
`hl.*` function of the same name. Programs do the same through the socket named by
`KINESIS_SOCKET`, one JSON per line:
`{"configure": {"reason": "…", "changes": [{"kind": …, "name": …, "value": …}]}}`.

A program can keep settings of its own in the same database, under its name and
with a schema version of its own, and be told when they change; `kinesis domain`
reads them from anywhere. The messages are in [docs/KINESIS-DB.md](docs/KINESIS-DB.md)
(in French).

## Status

| Working, covered by tests | Not there yet |
|---|---|
| Tiling (`dwindle`, `master`, scrolling, monocle), free plane, islands, groups, special workspaces | Validation on varied hardware |
| Zoom, atlas, one universe per monitor, place favorites, sleeping windows, session restore | A published package |
| Several screens, hotplug, HiDPI, X11 applications | HDR on a real HDR screen |
| Screen sharing, session lock, touchpad gestures, touchscreens, input methods, night light (`wlsunset`, `gammastep`) | A real session drawn by wgpu |

Next: an extension of the schema of `kinesis.db` for kinesis_desktop.

## Repository

| Crate | Role |
|---|---|
| `kinesis` | The compositor: protocols, rendering, shaders, input |
| `kinesis-core` | Plane, screens, layouts; knows nothing about Wayland |
| `kinesis-motion` | Springs, momentum, curves |
| `kinesis-gpu` | The wgpu renderer |
| `kinesis-config` | The Lua engine and the `hl.*` and `kinesis.*` APIs |
| `kinesis-base` | The settings database, on [Turso](https://github.com/tursodatabase/turso) |
| `kinesis-ipc`, `hyprctl` | Control sockets and the command line |
| `kinesis-banc`, `kinesis-amorce`, `xtask` | Test bench, virtual machine, tools |

`scripts/check.sh` runs everything: format, lints, tests, virtual machines,
purity and licenses. Code comments are in English; the documentation, the
commits and most identifiers are in French.

## Credits and license

GPL-3.0-or-later. Code and texts taken from other projects are listed in
[CREDITS.md](CREDITS.md) with their licenses. The infinite plane owes a lot to
[driftwm](https://github.com/malbiruk/driftwm). Kinesis is not affiliated with
Smithay or Hyprland.
