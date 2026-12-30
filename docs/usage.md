# Using Pulse

## Opening audio

    pulse                                # restore the saved playlist
    pulse track.flac                     # open one file as Default Action says
    pulse ~/Music/Album                  # open a folder of tracks as Default Action says
    pulse --replace track.flac           # replace the playlist, whatever Default Action says
    pulse --append ~/Music/Album         # add to the playlist, whatever Default Action says
    pulse --help                         # print command-line usage and exit
    pulse --version                      # print the Pulse version and exit

Files and folders given on the command line, opened from other apps, or dropped on either Pulse window replace the playlist or are added to it as the Default Action preference says. `--replace` and `--append` override it for one launch; the last of them given wins. When Pulse is already running, a second launch hands its files to the running window.

The File menu has Open Files and Open Folder (`Ctrl+O`, `Ctrl+Shift+O`), which replace the playlist, and Add Files and Add Folder, which add to it. The `+` button on the toolbar adds files too. Replacing a playlist with more than one track from Open Files, Open Folder, or drag and drop asks for confirmation before discarding the current playlist; external `--replace` launches replace immediately and show an undo toast.

Folders are scanned recursively up to 8 levels deep in natural name order (skipping symlink cycles). Supported formats are MP3, FLAC, Ogg Vorbis, Opus, AAC, ALAC, WAV, M4A, MP4 audio, Matroska (`.mka`), and WebM audio.

Track title, artist, album, duration, and embedded cover art are read from file tags, falling back to the filename and a placeholder icon when absent.

## The player

The top of the window is the player. It stays the same compact size whether the playlist is shown or not:

- The track playing, with its cover art, title, and artist and album.
- A live frequency spectrum, drawn on the GPU while playing and stopped while paused or while the window is hidden.
- The whole track's waveform, which is the seek bar: clicking or dragging anywhere along it seeks there, and the played part is drawn in the accent color. Waveforms decode once in the background and are cached on disk by file path, modification time, and size, so reopening a track is immediate.
- Shuffle, Previous, Play or Pause, Next, Repeat (off, repeat playlist, repeat one), and Stop After Current Track, with Mute and the volume slider below them (or beside them when a tiled window is at least 420 pixels wide).

With more than one track queued, pressing Previous (`Ctrl+Left`) restarts the current track when playback is more than 3 seconds in, and moves to the previous track otherwise; with a single track queued, Previous and Next are disabled.

## The playlist

The playlist button on the toolbar, or `F8`, shows or hides the playlist under the player. The main window has a fixed size and does not resize or maximize: it is 360 pixels wide, locks to the player height with the playlist hidden, and switches to 360 by 720 pixels with the playlist docked.

The playlist's header shows how many tracks it holds, and has Select Tracks, Clear Playlist, and Detach Playlist. Clearing the playlist or removing multiple selected tracks asks for confirmation; removing tracks, replacing, or clearing can be undone with `Ctrl+Z` before quitting. Each row has a drag handle at its start, its track number, title, artist, and duration, and a Track Actions menu with Move Up, Move Down, and Remove from Playlist. The track playing is highlighted.

With a mouse or touchpad:

- Click a row to select it, `Ctrl`+click to add or remove a row from the selection, and `Shift`+click to select the rows up to it.
- Double-click a row to play it.
- Drag rows by their handles to reorder them. Dragging a selected row moves all the selected rows together.

With a touchscreen, tapping a row plays it. Select Tracks starts choosing rows: each row shows a check, tapping or clicking a row chooses it or lets it go, and the header counts the rows chosen. A bar at the bottom of the playlist moves the chosen rows up or down, removes them, or ends choosing with Done (as `Escape` does).

## A playlist window of its own

Detach Playlist (`Ctrl+Shift+D`), or dragging the playlist's header off the window, moves the playlist into a window of its own, and the main window shrinks to the player. The playlist window has the same rows and header, with Add Files, Select Tracks, and Attach Playlist on its toolbar; only the detached playlist window can be resized freely in both directions and maximized.

Closing the main window while the playlist window is open hides the main window and turns the playlist window into a standalone player:

- Wide windows (680 pixels and wider) place Previous, Play or Pause, Next, and a scrubbable seek bar in the top toolbar alongside the playlist actions.
- Narrower windows place a floating timeline and playback controls pill at the bottom with the playlist scrolling behind it; Select Tracks temporarily replaces that pill with the selection actions bar.

Attach Playlist (`Ctrl+Shift+D`), dragging the playlist window's header onto the main window, or closing the playlist window while the main window is open puts the playlist back under the player at the fixed 360 by 720 pixel docked size. Closing the last visible window hides Pulse to the background while Keep in Background is enabled, or saves the playlist and quits otherwise. Reopening Pulse from the launcher, tray icon, or desktop media controls focuses the open standalone playlist window. `Ctrl+Q` in either window saves the playlist and quits Pulse. Pulse reopens with the playlist shown, hidden, or in its own window as it was.

## Preferences

Preferences (`Ctrl+,`) sets:

- Default Action: whether files opened from other apps or dropped on a window replace the playlist or are added to it.
- Keep in Background: open files from other apps without bringing the window forward.
- Global Shortcuts: Pulse registers ten global shortcut actions with no keys bound by default so they never collide with other applications. Previous Track jumps to the previous track. Play / Restart pauses when playing, plays the current track from 0:00 when paused, and starts playback from 0:00 of the current or first track when stopped. Pause / Unpause pauses when playing and resumes when paused. Stop stops playback and resets the track position to 0:00. Next Track advances to the next track. Previous Track and Next Track keep playback paused when invoked while paused or stopped. Stop After Current Track arms or clears stopping at the end of the current track. Seek Forward and Seek Backward step by 2% of the current track's duration and repeat while held. Volume Up and Volume Down step player volume by 5% and repeat while held. Preferences shows the current bindings when the desktop portal is active, and Configure Global Shortcuts opens the system configuration dialog where the portal supports it. If global shortcuts were declined, Preferences lets you open system shortcut settings (where supported) and try binding again without restarting Pulse.

The first two are saved in `$XDG_CONFIG_HOME/org.hexmoss.Pulse/config.toml` (defaults to `~/.config/org.hexmoss.Pulse/config.toml`), which Pulse follows while it runs:

```toml
open-mode = "append"          # or "replace", the default
keep-in-background = true     # false by default
```

## Desktop controls

Pulse registers on the session bus as `org.mpris.MediaPlayer2.pulse`, so desktop media controls and the lock screen show track metadata and cover art and control playback.

## Keyboard shortcuts

Both windows take these keys.

| Action | Shortcut |
| --- | --- |
| Play or pause | `Space` |
| Seek forward 5 seconds | `Right` |
| Seek backward 5 seconds | `Left` |
| Next track | `Ctrl+Right` |
| Previous track | `Ctrl+Left` |
| Raise volume | `=`, `+`, keypad `+`, `Ctrl+Up` |
| Lower volume | `-`, keypad `-`, `Ctrl+Down` |
| Mute or unmute | `M` |
| Toggle shuffle | `S` |
| Cycle repeat mode | `R` |
| Stop after current track | `Ctrl+Shift+S` |
| Open files | `Ctrl+O` |
| Open folder | `Ctrl+Shift+O` |
| Show or hide the playlist | `F8` |
| Detach or attach the playlist | `Ctrl+Shift+D` |
| Select the previous or next track | `Up`, `Down` |
| Select all tracks | `Ctrl+A` |
| Play the selected track | `Enter` |
| Move the selected tracks up or down | `Alt+Up`, `Alt+Down` |
| Remove the selected tracks | `Delete` |
| Clear the playlist | `Ctrl+L` |
| Undo removing tracks, replacing, or clearing the playlist | `Ctrl+Z` |
| Preferences | `Ctrl+,` |
| Quit | `Ctrl+Q` |

## State and cache paths

- The playlist, current track, playback position, volume, shuffle and repeat modes, and whether the playlist is shown or in its own window are saved in `$XDG_STATE_HOME/org.hexmoss.Pulse/state.json` (defaults to `~/.local/state/org.hexmoss.Pulse/state.json`).
- Computed track waveforms are cached under `$XDG_CACHE_HOME/org.hexmoss.Pulse` (defaults to `~/.cache/org.hexmoss.Pulse`).
- Set `RUST_LOG=debug` to enable diagnostic logging on stderr.
