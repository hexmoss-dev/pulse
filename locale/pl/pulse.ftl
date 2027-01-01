# Polish translation for Pulse.

translator-credits = sachesi
about-summary = Odtwarzaj dźwięk

app-title = Odtwarzacz audio
window-title = { $title } — Odtwarzacz audio

empty-queue-title = Brak dźwięku w kolejce
empty-queue-description = Otwórz pliki lub foldery audio albo przeciągnij je tutaj, aby słuchać.
queue-empty-description = Otwarte lub dodane utwory pojawią się tutaj.

action-open-files = Otwórz pliki…
action-open-folder = Otwórz folder…
action-add-files = Dodaj pliki…
action-add-folder = Dodaj folder…
action-clear-playlist = Wyczyść listę odtwarzania
action-clear = Wyczyść
action-replace = Zastąp
action-show-playlist = Pokaż listę odtwarzania
action-hide-playlist = Ukryj listę odtwarzania
action-detach-playlist = Odłącz listę odtwarzania
action-attach-playlist = Dołącz listę odtwarzania
action-select-tracks = Zaznacz utwory
action-select-all = Zaznacz wszystko
action-jump-to-current = Przejdź do bieżącego utworu
action-done = Gotowe
action-cancel = Anuluj
action-quit = Zakończ
action-preferences = Preferencje
action-track-actions = Czynności utworu
action-play = Odtwórz
action-pause = Wstrzymaj
action-stop = Zatrzymaj
action-stop-after-current = Zatrzymaj po bieżącym utworze
action-undo = Cofnij
action-previous = Poprzedni utwór
action-next = Następny utwór
action-shuffle = Losowo
action-repeat-off = Bez powtarzania
action-repeat-queue = Powtarzaj listę odtwarzania
action-repeat-one = Powtarzaj jeden utwór
action-mute = Wycisz
action-unmute = Włącz dźwięk
action-remove-track = Usuń z listy odtwarzania
action-remove-selected = Usuń
action-move-up = Przesuń w górę
action-move-down = Przesuń w dół
action-configure-shortcuts = Skonfiguruj skróty globalne
action-try-again = Spróbuj ponownie

menu-file = Plik
menu-view = Widok
menu-repeat = Powtarzanie

dialog-open-files = Otwórz pliki audio
dialog-open-folder = Otwórz folder audio
filter-audio = Pliki audio

playlist-heading = Lista odtwarzania
queue-track-count =
    { $count ->
        [one] { $count } utwór
        [few] { $count } utwory
        [many] { $count } utworów
       *[other] { $count } utworów
    }
playlist-selected-count = Zaznaczono: { $count }

waveform-accessible-name = Pozycja odtwarzania
spectrum-accessible-name = Widmo audio na żywo
volume-accessible-name = Głośność
standalone-controls-accessible-name = Sterowanie odtwarzaniem
unknown-artist = Nieznany wykonawca

preferences-general = Ogólne
preferences-opening = Otwieranie plików
preferences-open-mode = Domyślna czynność
preferences-open-mode-description = Dla plików otwieranych z innych aplikacji lub upuszczanych na okno
open-mode-replace = Zastąp listę odtwarzania
open-mode-append = Dodaj do listy odtwarzania
preferences-keep-in-background = Pozostaw w tle
preferences-keep-in-background-description = Otwieraj pliki z innych aplikacji bez wysuwania okna na wierzch
preferences-global-shortcuts = Skróty globalne
global-shortcuts-connecting = Sprawdzanie obsługi skrótów globalnych…
global-shortcuts-ready = Steruj odtwarzaniem klawiszami działającymi w każdej aplikacji.
global-shortcuts-fixed = Klawisze odtwarzania ustawia się w ustawieniach systemu.
global-shortcuts-declined = Odrzucono skróty globalne. Zezwól na nie w ustawieniach systemu i spróbuj ponownie.
global-shortcuts-unavailable = Skróty globalne są niedostępne w tym systemie.
global-shortcuts-not-set = Nie ustawiono
global-shortcut-play = Odtwórz / Od początku
global-shortcut-pause = Wstrzymaj / Wznów

shortcut-section-playback = Odtwarzanie
shortcut-section-playlist = Lista odtwarzania
shortcut-play-pause = Odtwórz / Wstrzymaj
shortcut-seek-forward = Przewiń do przodu
shortcut-seek-backward = Przewiń do tyłu
shortcut-volume-up = Zwiększ głośność
shortcut-volume-down = Zmniejsz głośność
shortcut-cycle-repeat = Zmień tryb powtarzania
shortcut-toggle-playlist = Pokaż / Ukryj listę odtwarzania
shortcut-detach-playlist = Odłącz / Dołącz listę odtwarzania
shortcut-select-previous = Zaznacz poprzedni utwór
shortcut-select-next = Zaznacz następny utwór
shortcut-play-selected = Odtwórz zaznaczony utwór
shortcut-move-selected-up = Przesuń zaznaczone utwory w górę
shortcut-move-selected-down = Przesuń zaznaczone utwory w dół
shortcut-remove-selected = Usuń zaznaczone utwory

toast-no-audio-found = Nie znaleziono obsługiwanych plików audio
toast-cannot-open = Nie można odtworzyć „{ $name }”: { $error }
toast-cannot-choose = Nie można otworzyć okna wyboru plików: { $error }
toast-cannot-configure-shortcuts = Nie można skonfigurować skrótów globalnych: { $error }
toast-global-shortcuts-still-declined = Skróty globalne są nadal odrzucone. Najpierw zezwól na nie w ustawieniach systemu.
toast-playlist-cleared = Wyczyszczono listę odtwarzania
toast-playlist-replaced = Zastąpiono listę odtwarzania

confirm-clear-playlist-title = Wyczyścić listę odtwarzania?
confirm-clear-playlist-body =
    { $count ->
        [one] Usunąć { $count } utwór z listy odtwarzania? Odtwarzanie zostanie zatrzymane. Można to cofnąć przed zamknięciem.
        [few] Usunąć { $count } utwory z listy odtwarzania? Odtwarzanie zostanie zatrzymane. Można to cofnąć przed zamknięciem.
        [many] Usunąć { $count } utworów z listy odtwarzania? Odtwarzanie zostanie zatrzymane. Można to cofnąć przed zamknięciem.
       *[other] Usunąć { $count } utworów z listy odtwarzania? Odtwarzanie zostanie zatrzymane. Można to cofnąć przed zamknięciem.
    }
confirm-remove-tracks-title =
    { $count ->
        [one] Usunąć { $count } utwór?
        [few] Usunąć { $count } utwory?
        [many] Usunąć { $count } utworów?
       *[other] Usunąć { $count } utworów?
    }
confirm-remove-tracks-body =
    { $count ->
        [one] Usunąć { $count } zaznaczony utwór z listy odtwarzania? Można to cofnąć przed zamknięciem.
        [few] Usunąć { $count } zaznaczone utwory z listy odtwarzania? Można to cofnąć przed zamknięciem.
        [many] Usunąć { $count } zaznaczonych utworów z listy odtwarzania? Można to cofnąć przed zamknięciem.
       *[other] Usunąć { $count } zaznaczonych utworów z listy odtwarzania? Można to cofnąć przed zamknięciem.
    }
confirm-replace-playlist-title = Zastąpić listę odtwarzania?
confirm-replace-playlist-body =
    { $count ->
        [one] Zastąpić { $count } utwór na liście odtwarzania? Można to cofnąć przed zamknięciem.
        [few] Zastąpić { $count } utwory na liście odtwarzania? Można to cofnąć przed zamknięciem.
        [many] Zastąpić { $count } utworów na liście odtwarzania? Można to cofnąć przed zamknięciem.
       *[other] Zastąpić { $count } utworów na liście odtwarzania? Można to cofnąć przed zamknięciem.
    }
