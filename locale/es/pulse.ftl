# Spanish translation for Pulse.

translator-credits = sachesi
about-summary = Reproducir audio

app-title = Reproductor de audio
window-title = { $title } — Reproductor de audio

empty-queue-title = No hay audio en la cola
empty-queue-description = Abra archivos o carpetas de audio, o arrástrelos aquí para escuchar.
queue-empty-description = Las pistas que abra o añada aparecen aquí.

action-open-files = Abrir archivos…
action-open-folder = Abrir carpeta…
action-add-files = Añadir archivos…
action-add-folder = Añadir carpeta…
action-clear-playlist = Vaciar lista de reproducción
action-clear = Vaciar
action-replace = Reemplazar
action-show-playlist = Mostrar lista de reproducción
action-hide-playlist = Ocultar lista de reproducción
action-detach-playlist = Desacoplar lista de reproducción
action-attach-playlist = Acoplar lista de reproducción
action-select-tracks = Seleccionar pistas
action-select-all = Seleccionar todo
action-jump-to-current = Ir a la pista actual
action-done = Listo
action-cancel = Cancelar
action-quit = Salir
action-preferences = Preferencias
action-track-actions = Acciones de pista
action-play = Reproducir
action-pause = Pausar
action-stop = Detener
action-stop-after-current = Detener tras la pista actual
action-undo = Deshacer
action-previous = Pista anterior
action-next = Pista siguiente
action-shuffle = Aleatorio
action-repeat-off = Sin repetición
action-repeat-queue = Repetir lista de reproducción
action-repeat-one = Repetir una pista
action-mute = Silenciar
action-unmute = Activar sonido
action-remove-track = Quitar de la lista de reproducción
action-remove-selected = Quitar
action-move-up = Subir
action-move-down = Bajar
action-configure-shortcuts = Configurar atajos globales
action-try-again = Reintentar

menu-file = Archivo
menu-view = Ver
menu-repeat = Repetir

dialog-open-files = Abrir archivos de audio
dialog-open-folder = Abrir carpeta de audio
filter-audio = Archivos de audio

playlist-heading = Lista de reproducción
queue-track-count =
    { $count ->
        [one] { $count } pista
       *[other] { $count } pistas
    }
playlist-selected-count = { $count } seleccionadas

waveform-accessible-name = Posición de reproducción
spectrum-accessible-name = Espectro de audio en vivo
volume-accessible-name = Volumen
standalone-controls-accessible-name = Controles de reproducción
unknown-artist = Artista desconocido

preferences-general = General
preferences-opening = Apertura de archivos
preferences-open-mode = Acción predeterminada
preferences-open-mode-description = Para archivos abiertos desde otras aplicaciones o arrastrados a una ventana
open-mode-replace = Reemplazar lista de reproducción
open-mode-append = Añadir a la lista de reproducción
preferences-keep-in-background = Mantener en segundo plano
preferences-keep-in-background-description = Abrir archivos desde otras aplicaciones sin traer la ventana al frente
preferences-global-shortcuts = Atajos globales
global-shortcuts-connecting = Comprobando compatibilidad con atajos globales…
global-shortcuts-ready = Controle la reproducción con teclas que funcionan en cualquier aplicación.
global-shortcuts-fixed = Las teclas de reproducción se configuran en los ajustes del sistema.
global-shortcuts-declined = Se rechazaron los atajos globales. Permítalos en los ajustes del sistema y vuelva a intentarlo.
global-shortcuts-unavailable = Los atajos globales no están disponibles en este sistema.
global-shortcuts-not-set = Sin asignar
global-shortcut-play = Reproducir / Reiniciar
global-shortcut-pause = Pausar / Reanudar

shortcut-section-playback = Reproducción
shortcut-section-playlist = Lista de reproducción
shortcut-play-pause = Reproducir / Pausar
shortcut-seek-forward = Avanzar
shortcut-seek-backward = Retroceder
shortcut-volume-up = Subir volumen
shortcut-volume-down = Bajar volumen
shortcut-cycle-repeat = Cambiar modo de repetición
shortcut-toggle-playlist = Mostrar / Ocultar lista de reproducción
shortcut-detach-playlist = Desacoplar / Acoplar lista de reproducción
shortcut-select-previous = Seleccionar pista anterior
shortcut-select-next = Seleccionar pista siguiente
shortcut-play-selected = Reproducir pista seleccionada
shortcut-move-selected-up = Subir pistas seleccionadas
shortcut-move-selected-down = Bajar pistas seleccionadas
shortcut-remove-selected = Quitar pistas seleccionadas

toast-no-audio-found = No se encontraron archivos de audio compatibles
toast-cannot-open = No se puede reproducir «{ $name }»: { $error }
toast-cannot-choose = No se puede abrir el selector de archivos: { $error }
toast-cannot-configure-shortcuts = No se pueden configurar los atajos globales: { $error }
toast-global-shortcuts-still-declined = Los atajos globales siguen rechazados. Permítalos primero en los ajustes del sistema.
toast-playlist-cleared = Lista de reproducción vaciada
toast-playlist-replaced = Lista de reproducción reemplazada

confirm-clear-playlist-title = ¿Vaciar la lista de reproducción?
confirm-clear-playlist-body =
    { $count ->
        [one] ¿Quitar { $count } pista de la lista de reproducción? Se detendrá la reproducción. Puede deshacer esto antes de salir.
       *[other] ¿Quitar { $count } pistas de la lista de reproducción? Se detendrá la reproducción. Puede deshacer esto antes de salir.
    }
confirm-remove-tracks-title =
    { $count ->
        [one] ¿Quitar { $count } pista?
       *[other] ¿Quitar { $count } pistas?
    }
confirm-remove-tracks-body =
    { $count ->
        [one] ¿Quitar { $count } pista seleccionada de la lista de reproducción? Puede deshacer esto antes de salir.
       *[other] ¿Quitar { $count } pistas seleccionadas de la lista de reproducción? Puede deshacer esto antes de salir.
    }
confirm-replace-playlist-title = ¿Reemplazar la lista de reproducción?
confirm-replace-playlist-body =
    { $count ->
        [one] ¿Reemplazar { $count } pista de la lista de reproducción? Puede deshacer esto antes de salir.
       *[other] ¿Reemplazar las { $count } pistas de la lista de reproducción? Puede deshacer esto antes de salir.
    }
