# English strings for Pulse.

translator-credits = translator-credits
about-summary = Play audio

app-title = Audio Player
window-title = { $title } — Audio Player

empty-queue-title = No Audio Queued
empty-queue-description = Open audio files or folders, or drop them here to listen.
queue-empty-description = Tracks you open or add appear here.

action-open-files = Open Files…
action-open-folder = Open Folder…
action-add-files = Add Files…
action-add-folder = Add Folder…
action-clear-playlist = Clear Playlist
action-clear = Clear
action-replace = Replace
action-show-playlist = Show Playlist
action-hide-playlist = Hide Playlist
action-detach-playlist = Detach Playlist
action-attach-playlist = Attach Playlist
action-select-tracks = Select Tracks
action-select-all = Select All
action-jump-to-current = Jump to Current Track
action-done = Done
action-cancel = Cancel
action-quit = Quit
action-preferences = Preferences
action-track-actions = Track Actions
action-play = Play
action-pause = Pause
action-stop = Stop
action-stop-after-current = Stop After Current Track
action-undo = Undo
action-previous = Previous Track
action-next = Next Track
action-shuffle = Shuffle
action-repeat-off = Repeat Off
action-repeat-queue = Repeat Playlist
action-repeat-one = Repeat One
action-mute = Mute
action-unmute = Unmute
action-remove-track = Remove from Playlist
action-remove-selected = Remove
action-move-up = Move Up
action-move-down = Move Down
action-configure-shortcuts = Configure Global Shortcuts
action-try-again = Try Again

menu-file = File
menu-view = View
menu-repeat = Repeat

dialog-open-files = Open Audio Files
dialog-open-folder = Open Audio Folder
filter-audio = Audio Files

playlist-heading = Playlist
queue-track-count =
    { $count ->
        [one] { $count } track
       *[other] { $count } tracks
    }
playlist-selected-count = { $count } Selected

waveform-accessible-name = Seek position
spectrum-accessible-name = Live audio spectrum
volume-accessible-name = Volume
standalone-controls-accessible-name = Playback controls
unknown-artist = Unknown Artist

preferences-general = General
preferences-opening = Opening Files
preferences-open-mode = Default Action
preferences-open-mode-description = For files opened from other apps or dropped on a window
open-mode-replace = Replace Playlist
open-mode-append = Add to Playlist
preferences-keep-in-background = Keep in Background
preferences-keep-in-background-description = Open files from other apps without bringing the window forward
preferences-global-shortcuts = Global Shortcuts
global-shortcuts-connecting = Checking for global shortcut support…
global-shortcuts-ready = Control playback with keys that work in every app.
global-shortcuts-fixed = Keys for playback are set in system settings.
global-shortcuts-declined = Global shortcuts were declined. Allow them in system settings, then try again.
global-shortcuts-unavailable = Global shortcuts are not available on this system.
global-shortcuts-not-set = Not Set
global-shortcut-play = Play / Restart
global-shortcut-pause = Pause / Unpause

shortcut-section-playback = Playback
shortcut-section-playlist = Playlist
shortcut-play-pause = Play / Pause
shortcut-seek-forward = Seek Forward
shortcut-seek-backward = Seek Backward
shortcut-volume-up = Volume Up
shortcut-volume-down = Volume Down
shortcut-cycle-repeat = Cycle Repeat Mode
shortcut-toggle-playlist = Show / Hide Playlist
shortcut-detach-playlist = Detach / Attach Playlist
shortcut-select-previous = Select Previous Track
shortcut-select-next = Select Next Track
shortcut-play-selected = Play Selected Track
shortcut-move-selected-up = Move Selected Tracks Up
shortcut-move-selected-down = Move Selected Tracks Down
shortcut-remove-selected = Remove Selected Tracks

toast-no-audio-found = No supported audio files found
toast-cannot-open = Cannot play “{ $name }”: { $error }
toast-cannot-choose = Cannot open file chooser: { $error }
toast-cannot-configure-shortcuts = Cannot configure global shortcuts: { $error }
toast-global-shortcuts-still-declined = Global shortcuts are still declined. Allow them in system settings first.
toast-playlist-cleared = Playlist cleared
toast-playlist-replaced = Playlist replaced

confirm-clear-playlist-title = Clear Playlist?
confirm-clear-playlist-body =
    { $count ->
        [one] Remove 1 track from the playlist? Playback will stop. You can undo this before quitting.
       *[other] Remove { $count } tracks from the playlist? Playback will stop. You can undo this before quitting.
    }
confirm-remove-tracks-title = Remove { $count } Tracks?
confirm-remove-tracks-body = Remove { $count } selected tracks from the playlist? You can undo this before quitting.
confirm-replace-playlist-title = Replace Playlist?
confirm-replace-playlist-body = Replace the { $count } tracks in the playlist? You can undo this before quitting.
