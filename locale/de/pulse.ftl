# German translation for Pulse.

translator-credits = sachesi
about-summary = Audio wiedergeben

app-title = Audioplayer
window-title = { $title } — Audioplayer

empty-queue-title = Kein Audio in der Warteschlange
empty-queue-description = Öffnen Sie Audiodateien oder Ordner oder ziehen Sie sie hierher, um zuzuhören.
queue-empty-description = Geöffnete oder hinzugefügte Titel erscheinen hier.

action-open-files = Dateien öffnen…
action-open-folder = Ordner öffnen…
action-add-files = Dateien hinzufügen…
action-add-folder = Ordner hinzufügen…
action-clear-playlist = Wiedergabeliste leeren
action-clear = Leeren
action-replace = Ersetzen
action-show-playlist = Wiedergabeliste anzeigen
action-hide-playlist = Wiedergabeliste ausblenden
action-detach-playlist = Wiedergabeliste abdocken
action-attach-playlist = Wiedergabeliste andocken
action-select-tracks = Titel auswählen
action-select-all = Alle auswählen
action-jump-to-current = Zum aktuellen Titel springen
action-done = Fertig
action-cancel = Abbrechen
action-quit = Beenden
action-preferences = Einstellungen
action-track-actions = Titelaktionen
action-play = Abspielen
action-pause = Pause
action-stop = Stopp
action-stop-after-current = Nach aktuellem Titel stoppen
action-undo = Rückgängig
action-previous = Vorheriger Titel
action-next = Nächster Titel
action-shuffle = Zufallswiedergabe
action-repeat-off = Wiederholung aus
action-repeat-queue = Wiedergabeliste wiederholen
action-repeat-one = Titel wiederholen
action-mute = Stummschalten
action-unmute = Stummschaltung aufheben
action-remove-track = Aus Wiedergabeliste entfernen
action-remove-selected = Entfernen
action-move-up = Nach oben
action-move-down = Nach unten
action-configure-shortcuts = Globale Tastenkürzel einrichten
action-try-again = Erneut versuchen

menu-file = Datei
menu-view = Ansicht
menu-repeat = Wiederholen

dialog-open-files = Audiodateien öffnen
dialog-open-folder = Audioordner öffnen
filter-audio = Audiodateien

playlist-heading = Wiedergabeliste
queue-track-count =
    { $count ->
        [one] { $count } Titel
       *[other] { $count } Titel
    }
playlist-selected-count = { $count } ausgewählt

waveform-accessible-name = Wiedergabeposition
spectrum-accessible-name = Live-Audiospektrum
volume-accessible-name = Lautstärke
standalone-controls-accessible-name = Wiedergabesteuerung
unknown-artist = Unbekannter Künstler

preferences-general = Allgemein
preferences-opening = Dateien öffnen
preferences-open-mode = Standardaktion
preferences-open-mode-description = Für Dateien aus anderen Apps oder beim Ablegen im Fenster
open-mode-replace = Wiedergabeliste ersetzen
open-mode-append = Zur Wiedergabeliste hinzufügen
preferences-keep-in-background = Im Hintergrund behalten
preferences-keep-in-background-description = Dateien aus anderen Apps öffnen, ohne das Fenster in den Vordergrund zu holen
preferences-global-shortcuts = Globale Tastenkürzel
global-shortcuts-connecting = Unterstützung für globale Tastenkürzel wird geprüft…
global-shortcuts-ready = Steuern Sie die Wiedergabe mit Tasten, die in jeder App funktionieren.
global-shortcuts-fixed = Wiedergabetasten werden in den Systemeinstellungen festgelegt.
global-shortcuts-declined = Globale Tastenkürzel wurden abgelehnt. Erlauben Sie sie in den Systemeinstellungen und versuchen Sie es erneut.
global-shortcuts-unavailable = Globale Tastenkürzel sind auf diesem System nicht verfügbar.
global-shortcuts-not-set = Nicht festgelegt
global-shortcut-play = Abspielen / Neu starten
global-shortcut-pause = Pause / Fortsetzen

shortcut-section-playback = Wiedergabe
shortcut-section-playlist = Wiedergabeliste
shortcut-play-pause = Abspielen / Pause
shortcut-seek-forward = Vorspulen
shortcut-seek-backward = Zurückspulen
shortcut-volume-up = Lauter
shortcut-volume-down = Leiser
shortcut-cycle-repeat = Wiederholungsmodus wechseln
shortcut-toggle-playlist = Wiedergabeliste anzeigen / ausblenden
shortcut-detach-playlist = Wiedergabeliste abdocken / andocken
shortcut-select-previous = Vorherigen Titel auswählen
shortcut-select-next = Nächsten Titel auswählen
shortcut-play-selected = Ausgewählten Titel abspielen
shortcut-move-selected-up = Ausgewählte Titel nach oben verschieben
shortcut-move-selected-down = Ausgewählte Titel nach unten verschieben
shortcut-remove-selected = Ausgewählte Titel entfernen

toast-no-audio-found = Keine unterstützten Audiodateien gefunden
toast-cannot-open = „{ $name }“ kann nicht abgespielt werden: { $error }
toast-cannot-choose = Dateiauswahl konnte nicht geöffnet werden: { $error }
toast-cannot-configure-shortcuts = Globale Tastenkürzel konnten nicht eingerichtet werden: { $error }
toast-global-shortcuts-still-declined = Globale Tastenkürzel sind weiterhin abgelehnt. Erlauben Sie sie zuerst in den Systemeinstellungen.
toast-playlist-cleared = Wiedergabeliste geleert
toast-playlist-replaced = Wiedergabeliste ersetzt

confirm-clear-playlist-title = Wiedergabeliste leeren?
confirm-clear-playlist-body =
    { $count ->
        [one] { $count } Titel aus der Wiedergabeliste entfernen? Die Wiedergabe wird gestoppt. Sie können dies vor dem Beenden rückgängig machen.
       *[other] { $count } Titel aus der Wiedergabeliste entfernen? Die Wiedergabe wird gestoppt. Sie können dies vor dem Beenden rückgängig machen.
    }
confirm-remove-tracks-title = { $count } Titel entfernen?
confirm-remove-tracks-body = { $count } ausgewählte Titel aus der Wiedergabeliste entfernen? Sie können dies vor dem Beenden rückgängig machen.
confirm-replace-playlist-title = Wiedergabeliste ersetzen?
confirm-replace-playlist-body = Die { $count } Titel in der Wiedergabeliste ersetzen? Sie können dies vor dem Beenden rückgängig machen.
