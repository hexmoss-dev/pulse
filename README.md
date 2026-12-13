# Pulse

The audio player of the Meridian desktop, written in Rust on `meridian-toolkit`
and `meridian-media`.

Pulse plays a queue of audio files or folders opened from the file chooser, the
command line, or drag-and-drop. It supports MP3, FLAC, Ogg Vorbis, Opus, AAC,
ALAC, WAV, M4A, and Matroska audio through PipeWire without pulling video codec
dependencies. Track title, artist, album, duration, and embedded cover art are
read from file tags, falling back to the filename and a placeholder icon when
absent.

The whole track's waveform acts as the seek bar, decoded once in the background
and cached on disk keyed by path, modification time, and size so reopening a
track is immediate. Clicking or dragging anywhere along the waveform seeks to
that position, with the played portion drawn in the accent color. Above the
waveform, a live frequency spectrum updates in place on the GPU through the
toolkit's `levels` view while playing and stops drawing when paused or hidden.

The queue supports drag-and-drop reordering, removing tracks, clearing, shuffle,
and repeat modes (off, repeat queue, repeat one), and persists across restarts
along with the current track, position, and volume. Pulse registers on the
session bus as `org.mpris.MediaPlayer2.pulse` so desktop media controls and the
lock screen control playback and show cover art.

## Keyboard shortcuts

- `Space`: Play or pause
- `Left` / `Right`: Seek backward or forward 5 seconds
- `Ctrl+Left` / `Ctrl+Right`: Previous or next track
- `Up` / `Down`: Raise or lower volume
- `M`: Mute or unmute
- `S`: Toggle shuffle
- `R`: Cycle repeat mode
- `Ctrl+O` / `Ctrl+Shift+O`: Open files or folder
- `F8`: Show or hide the queue panel
- `Ctrl+L`: Clear the queue

## Installing

On Fedora, install from the `sachesi/meridian` Copr repository:

    sudo dnf copr enable sachesi/meridian
    sudo dnf install pulse

## Building from source

    just build
    sudo just install                   # prefix /usr/local
    just prefix=$HOME/.local build install
    just set-default                    # once, per user

Building requires Rust 1.92 or newer, `just`, `gcc`, `clang-devel`, and
development headers for `fontconfig`, `wayland-client`, `xkbcommon`,
`libpipewire-0.3`, `libspa-0.2`, and `opus`. Running requires a Wayland session,
PipeWire, and a Vulkan loader. `just run` starts the debug build without
installing it, `just set-default` registers Pulse for all supported audio MIME
types, and `just uninstall` removes what `install` put in place with the same
prefix.

The interface is available in English and Ukrainian.

Licensed under GPL-3.0-or-later.
