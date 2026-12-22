# Using Pulse

## Opening audio

    pulse                                # restore the saved queue
    pulse track.flac                     # replace the queue with one file
    pulse ~/Music/Album                  # replace the queue with a folder of tracks

You can open files or folders from the window menu, with `Ctrl+O` (Open Files) or `Ctrl+Shift+O` (Open Folder), or choose Add Files and Add Folder to append to the current queue.

Dropping audio files or folders onto the window appends them to the queue. Folders are scanned recursively up to 8 levels deep in natural name order (skipping symlink cycles). Supported formats are MP3, FLAC, Ogg Vorbis, Opus, AAC, ALAC, WAV, M4A, MP4 audio, Matroska (`.mka`), and WebM audio.

Track title, artist, album, duration, and embedded cover art are read from file tags, falling back to the filename and a placeholder icon when absent.

## Waveform, spectrum, and playback

- The whole track's waveform acts as the seek bar. Clicking or dragging anywhere along the waveform seeks to that position, with the played portion drawn in the accent color.
- Waveforms decode once in the background and are cached on disk keyed by file path, modification time, and size, so reopening a track is immediate.
- Above the waveform, a live frequency spectrum renders on the GPU while playing and stops drawing when paused or when the window is hidden.
- Pressing Previous (`Ctrl+Left`) restarts the current track when playback is more than 3 seconds in, and moves to the previous track otherwise.

## Queue and desktop controls

Press `F8` or choose Show Queue / Hide Queue in the window menu to show or hide the queue panel. In the queue panel you can:

- Click a track to play it, or remove individual tracks.
- Drag rows to reorder them, or press `Alt+Up` and `Alt+Down` on a focused row.
- Toggle shuffle (`S`), cycle repeat mode (`R`: off, repeat queue, repeat one), or clear the queue (`Ctrl+L`).

Pulse registers on the session bus as `org.mpris.MediaPlayer2.pulse`, so desktop media controls and the lock screen show track metadata and cover art and control playback.

## Keyboard shortcuts

| Action | Shortcut |
| --- | --- |
| Play or pause | `Space` |
| Seek forward 5 seconds | `Right` |
| Seek backward 5 seconds | `Left` |
| Next track | `Ctrl+Right` |
| Previous track | `Ctrl+Left` |
| Raise volume | `Up` |
| Lower volume | `Down` |
| Mute or unmute | `M` |
| Toggle shuffle | `S` |
| Cycle repeat mode | `R` |
| Open files | `Ctrl+O` |
| Open folder | `Ctrl+Shift+O` |
| Show or hide queue panel | `F8` |
| Clear queue | `Ctrl+L` |
| Move track up or down in queue | `Alt+Up`, `Alt+Down` |

## State and cache paths

- Queue, current track, playback position, volume, shuffle, and repeat mode are saved in `$XDG_STATE_HOME/io.github.meridian_de.pulse/state.json` (defaults to `~/.local/state/io.github.meridian_de.pulse/state.json`).
- Computed track waveforms are cached under `$XDG_CACHE_HOME/io.github.meridian_de.pulse` (defaults to `~/.cache/io.github.meridian_de.pulse`).
- Set `RUST_LOG=debug` to enable diagnostic logging on stderr.
