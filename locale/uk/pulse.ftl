# Ukrainian translation for Pulse.

translator-credits = sachesi
about-summary = Програвач аудіо

app-title = Аудіопрогравач
window-title = { $title } — Аудіопрогравач

empty-queue-title = Черга порожня
empty-queue-description = Відкрийте аудіофайли чи теки або перетягніть їх сюди, щоб слухати.
queue-empty-description = Відкриті або додані треки з'являться тут.

action-open-files = Відкрити файли…
action-open-folder = Відкрити теку…
action-add-files = Додати файли…
action-add-folder = Додати теку…
action-clear-playlist = Очистити список відтворення
action-clear = Очистити
action-replace = Замінити
action-show-playlist = Показати список відтворення
action-hide-playlist = Сховати список відтворення
action-detach-playlist = Відкріпити список відтворення
action-attach-playlist = Прикріпити список відтворення
action-select-tracks = Вибрати треки
action-select-all = Вибрати все
action-jump-to-current = Перейти до поточного треку
action-done = Готово
action-cancel = Скасувати
action-quit = Вийти
action-preferences = Параметри
action-track-actions = Дії з треком
action-play = Відтворити
action-pause = Пауза
action-stop = Зупинити
action-stop-after-current = Зупинити після поточного треку
action-undo = Скасувати
action-previous = Попередній трек
action-next = Наступний трек
action-shuffle = Перемішати
action-repeat-off = Без повтору
action-repeat-queue = Повторювати список відтворення
action-repeat-one = Повторювати трек
action-mute = Вимкнути звук
action-unmute = Увімкнути звук
action-remove-track = Прибрати зі списку відтворення
action-remove-selected = Прибрати
action-move-up = Підняти вище
action-move-down = Опустити нижче
action-configure-shortcuts = Налаштувати глобальні скорочення
action-try-again = Спробувати знову

menu-file = Файл
menu-view = Перегляд
menu-repeat = Повтор

dialog-open-files = Відкрити аудіофайли
dialog-open-folder = Відкрити теку з аудіо
filter-audio = Аудіофайли

playlist-heading = Список відтворення
queue-track-count =
    { $count ->
        [one] { $count } трек
        [few] { $count } треки
        [many] { $count } треків
       *[other] { $count } треків
    }
playlist-selected-count = Вибрано: { $count }

waveform-accessible-name = Позиція відтворення
spectrum-accessible-name = Спектр аудіо в реальному часі
volume-accessible-name = Гучність
standalone-controls-accessible-name = Керування відтворенням
unknown-artist = Невідомий виконавець

preferences-general = Загальні
preferences-opening = Відкриття файлів
preferences-open-mode = Типова дія
preferences-open-mode-description = Для файлів, відкритих з інших застосунків або перетягнутих у вікно
open-mode-replace = Замінити список відтворення
open-mode-append = Додати до списку відтворення
preferences-keep-in-background = Залишати у фоні
preferences-keep-in-background-description = Відкривати файли з інших застосунків, не виводячи вікно на передній план
preferences-global-shortcuts = Глобальні скорочення
global-shortcuts-connecting = Перевірка підтримки глобальних скорочень…
global-shortcuts-ready = Керуйте відтворенням клавішами, які працюють у будь-якому застосунку.
global-shortcuts-fixed = Клавіші відтворення задаються в системних параметрах.
global-shortcuts-declined = Глобальні скорочення відхилено. Дозвольте їх у системних параметрах і спробуйте знову.
global-shortcuts-unavailable = Глобальні скорочення недоступні в цій системі.
global-shortcuts-not-set = Не задано
global-shortcut-play = Відтворити / спочатку
global-shortcut-pause = Пауза / продовжити

shortcut-section-playback = Відтворення
shortcut-section-playlist = Список відтворення
shortcut-play-pause = Відтворити / пауза
shortcut-seek-forward = Перемотати вперед
shortcut-seek-backward = Перемотати назад
shortcut-volume-up = Збільшити гучність
shortcut-volume-down = Зменшити гучність
shortcut-cycle-repeat = Змінити режим повтору
shortcut-toggle-playlist = Показати / сховати список відтворення
shortcut-detach-playlist = Відкріпити / прикріпити список відтворення
shortcut-select-previous = Вибрати попередній трек
shortcut-select-next = Вибрати наступний трек
shortcut-play-selected = Відтворити вибраний трек
shortcut-move-selected-up = Підняти вибрані треки
shortcut-move-selected-down = Опустити вибрані треки
shortcut-remove-selected = Прибрати вибрані треки

toast-no-audio-found = Підтримуваних аудіофайлів не знайдено
toast-cannot-open = Не вдалося відтворити «{ $name }»: { $error }
toast-cannot-choose = Не вдалося відкрити вибір файлів: { $error }
toast-cannot-configure-shortcuts = Не вдалося налаштувати глобальні скорочення: { $error }
toast-global-shortcuts-still-declined = Глобальні скорочення все ще відхилено. Спочатку дозвольте їх у системних параметрах.
toast-playlist-cleared = Список відтворення очищено
toast-playlist-replaced = Список відтворення замінено

confirm-clear-playlist-title = Очистити список відтворення?
confirm-clear-playlist-body =
    { $count ->
        [one] Прибрати { $count } трек зі списку відтворення? Відтворення зупиниться. Дію можна скасувати до виходу.
        [few] Прибрати { $count } треки зі списку відтворення? Відтворення зупиниться. Дію можна скасувати до виходу.
        [many] Прибрати { $count } треків зі списку відтворення? Відтворення зупиниться. Дію можна скасувати до виходу.
       *[other] Прибрати { $count } треків зі списку відтворення? Відтворення зупиниться. Дію можна скасувати до виходу.
    }
confirm-remove-tracks-title =
    { $count ->
        [one] Прибрати { $count } трек?
        [few] Прибрати { $count } треки?
        [many] Прибрати { $count } треків?
       *[other] Прибрати { $count } треків?
    }
confirm-remove-tracks-body =
    { $count ->
        [one] Прибрати { $count } вибраний трек зі списку відтворення? Дію можна скасувати до виходу.
        [few] Прибрати { $count } вибрані треки зі списку відтворення? Дію можна скасувати до виходу.
        [many] Прибрати { $count } вибраних треків зі списку відтворення? Дію можна скасувати до виходу.
       *[other] Прибрати { $count } вибраних треків зі списку відтворення? Дію можна скасувати до виходу.
    }
confirm-replace-playlist-title = Замінити список відтворення?
confirm-replace-playlist-body =
    { $count ->
        [one] Замінити { $count } трек у списку відтворення? Дію можна скасувати до виходу.
        [few] Замінити { $count } треки у списку відтворення? Дію можна скасувати до виходу.
        [many] Замінити { $count } треків у списку відтворення? Дію можна скасувати до виходу.
       *[other] Замінити { $count } треків у списку відтворення? Дію можна скасувати до виходу.
    }
