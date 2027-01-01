# French translation for Pulse.

translator-credits = sachesi
about-summary = Lire de l’audio

app-title = Lecteur audio
window-title = { $title } — Lecteur audio

empty-queue-title = Aucun audio en file d’attente
empty-queue-description = Ouvrez des fichiers ou dossiers audio, ou déposez-les ici pour les écouter.
queue-empty-description = Les pistes que vous ouvrez ou ajoutez apparaissent ici.

action-open-files = Ouvrir des fichiers…
action-open-folder = Ouvrir un dossier…
action-add-files = Ajouter des fichiers…
action-add-folder = Ajouter un dossier…
action-clear-playlist = Vider la liste de lecture
action-clear = Vider
action-replace = Remplacer
action-show-playlist = Afficher la liste de lecture
action-hide-playlist = Masquer la liste de lecture
action-detach-playlist = Détacher la liste de lecture
action-attach-playlist = Rattacher la liste de lecture
action-select-tracks = Sélectionner des pistes
action-select-all = Tout sélectionner
action-jump-to-current = Aller à la piste en cours
action-done = Terminé
action-cancel = Annuler
action-quit = Quitter
action-preferences = Préférences
action-track-actions = Actions de piste
action-play = Lire
action-pause = Pause
action-stop = Arrêter
action-stop-after-current = Arrêter après la piste en cours
action-undo = Annuler
action-previous = Piste précédente
action-next = Piste suivante
action-shuffle = Aléatoire
action-repeat-off = Répétition désactivée
action-repeat-queue = Répéter la liste de lecture
action-repeat-one = Répéter une piste
action-mute = Couper le son
action-unmute = Rétablir le son
action-remove-track = Retirer de la liste de lecture
action-remove-selected = Retirer
action-move-up = Monter
action-move-down = Descendre
action-configure-shortcuts = Configurer les raccourcis globaux
action-try-again = Réessayer

menu-file = Fichier
menu-view = Affichage
menu-repeat = Répétition

dialog-open-files = Ouvrir des fichiers audio
dialog-open-folder = Ouvrir un dossier audio
filter-audio = Fichiers audio

playlist-heading = Liste de lecture
queue-track-count =
    { $count ->
        [one] { $count } piste
       *[other] { $count } pistes
    }
playlist-selected-count = { $count } sélectionnées

waveform-accessible-name = Position de lecture
spectrum-accessible-name = Spectre audio en direct
volume-accessible-name = Volume
standalone-controls-accessible-name = Contrôles de lecture
unknown-artist = Artiste inconnu

preferences-general = Général
preferences-opening = Ouverture des fichiers
preferences-open-mode = Action par défaut
preferences-open-mode-description = Pour les fichiers ouverts depuis d’autres applications ou déposés dans une fenêtre
open-mode-replace = Remplacer la liste de lecture
open-mode-append = Ajouter à la liste de lecture
preferences-keep-in-background = Garder en arrière-plan
preferences-keep-in-background-description = Ouvrir les fichiers d’autres applications sans mettre la fenêtre au premier plan
preferences-global-shortcuts = Raccourcis globaux
global-shortcuts-connecting = Vérification de la prise en charge des raccourcis globaux…
global-shortcuts-ready = Contrôlez la lecture avec des touches actives dans chaque application.
global-shortcuts-fixed = Les touches de lecture sont définies dans les paramètres système.
global-shortcuts-declined = Les raccourcis globaux ont été refusés. Autorisez-les dans les paramètres système puis réessayez.
global-shortcuts-unavailable = Les raccourcis globaux ne sont pas disponibles sur ce système.
global-shortcuts-not-set = Non défini
global-shortcut-play = Lire / Redémarrer
global-shortcut-pause = Pause / Reprendre

shortcut-section-playback = Lecture
shortcut-section-playlist = Liste de lecture
shortcut-play-pause = Lire / Pause
shortcut-seek-forward = Avancer
shortcut-seek-backward = Reculer
shortcut-volume-up = Augmenter le volume
shortcut-volume-down = Diminuer le volume
shortcut-cycle-repeat = Changer de mode de répétition
shortcut-toggle-playlist = Afficher / Masquer la liste de lecture
shortcut-detach-playlist = Détacher / Rattacher la liste de lecture
shortcut-select-previous = Sélectionner la piste précédente
shortcut-select-next = Sélectionner la piste suivante
shortcut-play-selected = Lire la piste sélectionnée
shortcut-move-selected-up = Monter les pistes sélectionnées
shortcut-move-selected-down = Descendre les pistes sélectionnées
shortcut-remove-selected = Retirer les pistes sélectionnées

toast-no-audio-found = Aucun fichier audio pris en charge trouvé
toast-cannot-open = Impossible de lire « { $name } » : { $error }
toast-cannot-choose = Impossible d’ouvrir le sélecteur de fichiers : { $error }
toast-cannot-configure-shortcuts = Impossible de configurer les raccourcis globaux : { $error }
toast-global-shortcuts-still-declined = Les raccourcis globaux sont toujours refusés. Autorisez-les d’abord dans les paramètres système.
toast-playlist-cleared = Liste de lecture vidée
toast-playlist-replaced = Liste de lecture remplacée

confirm-clear-playlist-title = Vider la liste de lecture ?
confirm-clear-playlist-body =
    { $count ->
        [one] Retirer { $count } piste de la liste de lecture ? La lecture s’arrêtera. Vous pouvez annuler avant de quitter.
       *[other] Retirer { $count } pistes de la liste de lecture ? La lecture s’arrêtera. Vous pouvez annuler avant de quitter.
    }
confirm-remove-tracks-title =
    { $count ->
        [one] Retirer { $count } piste ?
       *[other] Retirer { $count } pistes ?
    }
confirm-remove-tracks-body =
    { $count ->
        [one] Retirer { $count } piste sélectionnée de la liste de lecture ? Vous pouvez annuler avant de quitter.
       *[other] Retirer { $count } pistes sélectionnées de la liste de lecture ? Vous pouvez annuler avant de quitter.
    }
confirm-replace-playlist-title = Remplacer la liste de lecture ?
confirm-replace-playlist-body =
    { $count ->
        [one] Remplacer { $count } piste dans la liste de lecture ? Vous pouvez annuler avant de quitter.
       *[other] Remplacer les { $count } pistes de la liste de lecture ? Vous pouvez annuler avant de quitter.
    }
