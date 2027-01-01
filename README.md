# Pulse

The audio player of the Meridian desktop, written in Rust on `meridian-toolkit` and `meridian-media`.

![Pulse compact player deck with embedded cover art, whole-track waveform seek bar, playback controls, and volume slider](data/screenshots/compact.png)

## What it does

- Plays MP3, FLAC, Ogg Vorbis, Opus, AAC, ALAC, WAV, M4A, MP4 audio, Matroska, and WebM audio directly through PipeWire without video codec dependencies.
- Opens audio files and folders from the command line, file chooser, or drag-and-drop, reading tags and embedded cover art.
- Draws an interactive whole-track waveform seek bar decoded once in the background and cached on disk by path, modification time, and size.
- Renders a live GPU frequency spectrum above the waveform while playing and stops drawing when paused or hidden.
- Keeps a persistent playback queue with drag-and-drop and keyboard reordering, shuffle, and repeat modes across restarts.
- Registers on the session bus as `org.mpris.MediaPlayer2.pulse` for desktop and lock screen media controls.

> [!NOTE]
> Pulse runs natively on Wayland and requires PipeWire and a Vulkan loader.

## Packages

Fedora 44, 45, and Rawhide, from [Copr](https://copr.fedorainfracloud.org/coprs/sachesi/meridian/):

    sudo dnf copr enable sachesi/meridian
    sudo dnf install pulse

openSUSE Tumbleweed and Slowroll, from [OBS](https://build.opensuse.org/project/show/home:sachesi:meridian) (replace `openSUSE_Tumbleweed` with `openSUSE_Slowroll` for Slowroll, or `openSUSE_Factory_ARM` on aarch64):

    sudo zypper addrepo https://download.opensuse.org/repositories/home:/sachesi:/meridian/openSUSE_Tumbleweed/home:sachesi:meridian.repo
    sudo zypper refresh
    sudo zypper install pulse

Arch Linux, from the AUR package [meridian-pulse](https://aur.archlinux.org/packages/meridian-pulse):

    git clone https://aur.archlinux.org/meridian-pulse.git
    cd meridian-pulse
    makepkg -si

Vendored source archives and checksums are attached to each [release](https://github.com/hexmoss-dev/pulse/releases).

## Building

    just build
    sudo just install                   # prefix /usr/local
    just prefix=$HOME/.local build install
    just set-default                    # once, per user

Building requires Rust 1.92 or newer, `just`, `gcc`, `clang-devel`, `cmake`, and development packages for `fontconfig`, `wayland-client`, `xkbcommon`, `libpipewire-0.3`, `libspa-0.2`, and `opus`. [docs/installing.md](docs/installing.md) covers dependencies, staging with `DESTDIR`, and removal.

## Documentation

- [Installing](docs/installing.md)
- [Using Pulse](docs/usage.md)
- [Contributing](CONTRIBUTING.md)

The interface is available in English, Russian, and Ukrainian.

Pulse is free software under the GNU General Public License, version 3 or later; see [LICENSE](LICENSE).
