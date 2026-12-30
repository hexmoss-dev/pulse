# Russian translation for Pulse.

translator-credits = sachesi
about-summary = Проигрыватель аудио

app-title = Аудиопроигрыватель
window-title = { $title } — Аудиопроигрыватель

empty-queue-title = Очередь пуста
empty-queue-description = Откройте аудиофайлы или папки либо перетащите их сюда, чтобы слушать.
queue-empty-description = Открытые или добавленные треки появятся здесь.

action-open-files = Открыть файлы…
action-open-folder = Открыть папку…
action-add-files = Добавить файлы…
action-add-folder = Добавить папку…
action-clear-playlist = Очистить список воспроизведения
action-clear = Очистить
action-replace = Заменить
action-show-playlist = Показать список воспроизведения
action-hide-playlist = Скрыть список воспроизведения
action-detach-playlist = Открепить список воспроизведения
action-attach-playlist = Прикрепить список воспроизведения
action-select-tracks = Выбрать треки
action-select-all = Выбрать всё
action-jump-to-current = Перейти к текущему треку
action-done = Готово
action-cancel = Отмена
action-quit = Выйти
action-preferences = Параметры
action-track-actions = Действия с треком
action-play = Воспроизвести
action-pause = Пауза
action-stop = Остановить
action-stop-after-current = Остановить после текущего трека
action-undo = Отменить
action-previous = Предыдущий трек
action-next = Следующий трек
action-shuffle = Перемешать
action-repeat-off = Без повтора
action-repeat-queue = Повторять список воспроизведения
action-repeat-one = Повторять трек
action-mute = Выключить звук
action-unmute = Включить звук
action-remove-track = Убрать из списка воспроизведения
action-remove-selected = Убрать
action-move-up = Переместить выше
action-move-down = Переместить ниже
action-configure-shortcuts = Настроить глобальные сочетания
action-try-again = Попробовать снова

menu-file = Файл
menu-view = Вид
menu-repeat = Повтор

dialog-open-files = Открыть аудиофайлы
dialog-open-folder = Открыть папку с аудио
filter-audio = Аудиофайлы

playlist-heading = Список воспроизведения
queue-track-count =
    { $count ->
        [one] { $count } трек
        [few] { $count } трека
        [many] { $count } треков
       *[other] { $count } треков
    }
playlist-selected-count = Выбрано: { $count }

waveform-accessible-name = Позиция воспроизведения
spectrum-accessible-name = Спектр аудио в реальном времени
volume-accessible-name = Громкость
standalone-controls-accessible-name = Управление воспроизведением
unknown-artist = Неизвестный исполнитель

preferences-general = Общие
preferences-opening = Открытие файлов
preferences-open-mode = Действие по умолчанию
preferences-open-mode-description = Для файлов, открытых из других приложений или перетащенных в окно
open-mode-replace = Заменить список воспроизведения
open-mode-append = Добавить в список воспроизведения
preferences-keep-in-background = Оставлять в фоне
preferences-keep-in-background-description = Открывать файлы из других приложений, не выводя окно на передний план
preferences-global-shortcuts = Глобальные сочетания клавиш
global-shortcuts-connecting = Проверка поддержки глобальных сочетаний…
global-shortcuts-ready = Управляйте воспроизведением клавишами, которые работают в любом приложении.
global-shortcuts-fixed = Клавиши воспроизведения задаются в системных параметрах.
global-shortcuts-declined = Глобальные сочетания отклонены. Разрешите их в системных параметрах и попробуйте снова.
global-shortcuts-unavailable = Глобальные сочетания недоступны в этой системе.
global-shortcuts-not-set = Не задано
global-shortcut-play = Воспроизвести / сначала
global-shortcut-pause = Пауза / продолжить

shortcut-section-playback = Воспроизведение
shortcut-section-playlist = Список воспроизведения
shortcut-play-pause = Воспроизвести / пауза
shortcut-seek-forward = Перемотать вперёд
shortcut-seek-backward = Перемотать назад
shortcut-volume-up = Увеличить громкость
shortcut-volume-down = Уменьшить громкость
shortcut-cycle-repeat = Сменить режим повтора
shortcut-toggle-playlist = Показать / скрыть список воспроизведения
shortcut-detach-playlist = Открепить / прикрепить список воспроизведения
shortcut-select-previous = Выбрать предыдущий трек
shortcut-select-next = Выбрать следующий трек
shortcut-play-selected = Воспроизвести выбранный трек
shortcut-move-selected-up = Переместить выбранные треки выше
shortcut-move-selected-down = Переместить выбранные треки ниже
shortcut-remove-selected = Убрать выбранные треки

toast-no-audio-found = Поддерживаемые аудиофайлы не найдены
toast-cannot-open = Не удалось воспроизвести «{ $name }»: { $error }
toast-cannot-choose = Не удалось открыть выбор файлов: { $error }
toast-cannot-configure-shortcuts = Не удалось настроить глобальные сочетания: { $error }
toast-global-shortcuts-still-declined = Глобальные сочетания всё ещё отклонены. Сначала разрешите их в системных параметрах.
toast-playlist-cleared = Список воспроизведения очищен
toast-playlist-replaced = Список воспроизведения заменён

confirm-clear-playlist-title = Очистить список воспроизведения?
confirm-clear-playlist-body =
    { $count ->
        [one] Убрать { $count } трек из списка воспроизведения? Воспроизведение остановится. Действие можно отменить до выхода.
        [few] Убрать { $count } трека из списка воспроизведения? Воспроизведение остановится. Действие можно отменить до выхода.
        [many] Убрать { $count } треков из списка воспроизведения? Воспроизведение остановится. Действие можно отменить до выхода.
       *[other] Убрать { $count } треков из списка воспроизведения? Воспроизведение остановится. Действие можно отменить до выхода.
    }
confirm-remove-tracks-title =
    { $count ->
        [one] Убрать { $count } трек?
        [few] Убрать { $count } трека?
        [many] Убрать { $count } треков?
       *[other] Убрать { $count } треков?
    }
confirm-remove-tracks-body =
    { $count ->
        [one] Убрать { $count } выбранный трек из списка воспроизведения? Действие можно отменить до выхода.
        [few] Убрать { $count } выбранных трека из списка воспроизведения? Действие можно отменить до выхода.
        [many] Убрать { $count } выбранных треков из списка воспроизведения? Действие можно отменить до выхода.
       *[other] Убрать { $count } выбранных треков из списка воспроизведения? Действие можно отменить до выхода.
    }
confirm-replace-playlist-title = Заменить список воспроизведения?
confirm-replace-playlist-body =
    { $count ->
        [one] Заменить { $count } трек в списке воспроизведения? Действие можно отменить до выхода.
        [few] Заменить { $count } трека в списке воспроизведения? Действие можно отменить до выхода.
        [many] Заменить { $count } треков в списке воспроизведения? Действие можно отменить до выхода.
       *[other] Заменить { $count } треков в списке воспроизведения? Действие можно отменить до выхода.
    }
