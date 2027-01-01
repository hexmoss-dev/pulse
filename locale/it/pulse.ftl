# Italian translation for Pulse.

translator-credits = sachesi
about-summary = Riproduci audio

app-title = Riproduttore audio
window-title = { $title } — Riproduttore audio

empty-queue-title = Nessun audio in coda
empty-queue-description = Apri file o cartelle audio, oppure trascinali qui per ascoltarli.
queue-empty-description = Le tracce aperte o aggiunte appaiono qui.

action-open-files = Apri file…
action-open-folder = Apri cartella…
action-add-files = Aggiungi file…
action-add-folder = Aggiungi cartella…
action-clear-playlist = Svuota playlist
action-clear = Svuota
action-replace = Sostituisci
action-show-playlist = Mostra playlist
action-hide-playlist = Nascondi playlist
action-detach-playlist = Stacca playlist
action-attach-playlist = Aggancia playlist
action-select-tracks = Seleziona tracce
action-select-all = Seleziona tutto
action-jump-to-current = Vai alla traccia corrente
action-done = Fine
action-cancel = Annulla
action-quit = Esci
action-preferences = Preferenze
action-track-actions = Azioni traccia
action-play = Riproduci
action-pause = Pausa
action-stop = Ferma
action-stop-after-current = Ferma dopo la traccia corrente
action-undo = Annulla
action-previous = Traccia precedente
action-next = Traccia successiva
action-shuffle = Casuale
action-repeat-off = Ripetizione disattivata
action-repeat-queue = Ripeti playlist
action-repeat-one = Ripeti una traccia
action-mute = Disattiva audio
action-unmute = Riattiva audio
action-remove-track = Rimuovi dalla playlist
action-remove-selected = Rimuovi
action-move-up = Sposta su
action-move-down = Sposta giù
action-configure-shortcuts = Configura scorciatoie globali
action-try-again = Riprova

menu-file = File
menu-view = Visualizza
menu-repeat = Ripetizione

dialog-open-files = Apri file audio
dialog-open-folder = Apri cartella audio
filter-audio = File audio

playlist-heading = Playlist
queue-track-count =
    { $count ->
        [one] { $count } traccia
       *[other] { $count } tracce
    }
playlist-selected-count = { $count } selezionate

waveform-accessible-name = Posizione di riproduzione
spectrum-accessible-name = Spettro audio in tempo reale
volume-accessible-name = Volume
standalone-controls-accessible-name = Controlli di riproduzione
unknown-artist = Artista sconosciuto

preferences-general = Generali
preferences-opening = Apertura file
preferences-open-mode = Azione predefinita
preferences-open-mode-description = Per file aperti da altre app o trascinati in una finestra
open-mode-replace = Sostituisci playlist
open-mode-append = Aggiungi alla playlist
preferences-keep-in-background = Mantieni in secondo piano
preferences-keep-in-background-description = Apri file da altre app senza portare la finestra in primo piano
preferences-global-shortcuts = Scorciatoie globali
global-shortcuts-connecting = Verifica supporto scorciatoie globali…
global-shortcuts-ready = Controlla la riproduzione con tasti validi in ogni applicazione.
global-shortcuts-fixed = I tasti di riproduzione si configurano nelle impostazioni di sistema.
global-shortcuts-declined = Le scorciatoie globali sono state rifiutate. Consentile nelle impostazioni di sistema e riprova.
global-shortcuts-unavailable = Le scorciatoie globali non sono disponibili su questo sistema.
global-shortcuts-not-set = Non impostata
global-shortcut-play = Riproduci / Riavvia
global-shortcut-pause = Pausa / Riprendi

shortcut-section-playback = Riproduzione
shortcut-section-playlist = Playlist
shortcut-play-pause = Riproduci / Pausa
shortcut-seek-forward = Avanti
shortcut-seek-backward = Indietro
shortcut-volume-up = Alza volume
shortcut-volume-down = Abbassa volume
shortcut-cycle-repeat = Cambia modalità ripetizione
shortcut-toggle-playlist = Mostra / Nascondi playlist
shortcut-detach-playlist = Stacca / Aggancia playlist
shortcut-select-previous = Seleziona traccia precedente
shortcut-select-next = Seleziona traccia successiva
shortcut-play-selected = Riproduci traccia selezionata
shortcut-move-selected-up = Sposta su tracce selezionate
shortcut-move-selected-down = Sposta giù tracce selezionate
shortcut-remove-selected = Rimuovi tracce selezionate

toast-no-audio-found = Nessun file audio supportato trovato
toast-cannot-open = Impossibile riprodurre «{ $name }»: { $error }
toast-cannot-choose = Impossibile aprire il selettore file: { $error }
toast-cannot-configure-shortcuts = Impossibile configurare le scorciatoie globali: { $error }
toast-global-shortcuts-still-declined = Le scorciatoie globali sono ancora rifiutate. Consentile prima nelle impostazioni di sistema.
toast-playlist-cleared = Playlist svuotata
toast-playlist-replaced = Playlist sostituita

confirm-clear-playlist-title = Svuotare la playlist?
confirm-clear-playlist-body =
    { $count ->
        [one] Rimuovere { $count } traccia dalla playlist? La riproduzione si fermerà. Puoi annullare prima di uscire.
       *[other] Rimuovere { $count } tracce dalla playlist? La riproduzione si fermerà. Puoi annullare prima di uscire.
    }
confirm-remove-tracks-title =
    { $count ->
        [one] Rimuovere { $count } traccia?
       *[other] Rimuovere { $count } tracce?
    }
confirm-remove-tracks-body =
    { $count ->
        [one] Rimuovere { $count } traccia selezionata dalla playlist? Puoi annullare prima di uscire.
       *[other] Rimuovere { $count } tracce selezionate dalla playlist? Puoi annullare prima di uscire.
    }
confirm-replace-playlist-title = Sostituire la playlist?
confirm-replace-playlist-body =
    { $count ->
        [one] Sostituire { $count } traccia nella playlist? Puoi annullare prima di uscire.
       *[other] Sostituire le { $count } tracce nella playlist? Puoi annullare prima di uscire.
    }
