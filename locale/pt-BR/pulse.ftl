# Brazilian Portuguese translation for Pulse.

translator-credits = sachesi
about-summary = Reproduzir áudio

app-title = Reprodutor de áudio
window-title = { $title } — Reprodutor de áudio

empty-queue-title = Nenhum áudio na fila
empty-queue-description = Abra arquivos ou pastas de áudio, ou arraste-os para cá para ouvir.
queue-empty-description = As faixas abertas ou adicionadas aparecem aqui.

action-open-files = Abrir arquivos…
action-open-folder = Abrir pasta…
action-add-files = Adicionar arquivos…
action-add-folder = Adicionar pasta…
action-clear-playlist = Limpar lista de reprodução
action-clear = Limpar
action-replace = Substituir
action-show-playlist = Mostrar lista de reprodução
action-hide-playlist = Ocultar lista de reprodução
action-detach-playlist = Destacar lista de reprodução
action-attach-playlist = Acoplar lista de reprodução
action-select-tracks = Selecionar faixas
action-select-all = Selecionar tudo
action-jump-to-current = Ir para a faixa atual
action-done = Concluído
action-cancel = Cancelar
action-quit = Sair
action-preferences = Preferências
action-track-actions = Ações da faixa
action-play = Reproduzir
action-pause = Pausar
action-stop = Parar
action-stop-after-current = Parar após a faixa atual
action-undo = Desfazer
action-previous = Faixa anterior
action-next = Próxima faixa
action-shuffle = Ordem aleatória
action-repeat-off = Sem repetição
action-repeat-queue = Repetir lista de reprodução
action-repeat-one = Repetir uma faixa
action-mute = Silenciar
action-unmute = Ativar som
action-remove-track = Remover da lista de reprodução
action-remove-selected = Remover
action-move-up = Mover para cima
action-move-down = Mover para baixo
action-configure-shortcuts = Configurar atalhos globais
action-try-again = Tentar novamente

menu-file = Arquivo
menu-view = Visualizar
menu-repeat = Repetir

dialog-open-files = Abrir arquivos de áudio
dialog-open-folder = Abrir pasta de áudio
filter-audio = Arquivos de áudio

playlist-heading = Lista de reprodução
queue-track-count =
    { $count ->
        [one] { $count } faixa
       *[other] { $count } faixas
    }
playlist-selected-count = { $count } selecionadas

waveform-accessible-name = Posição de reprodução
spectrum-accessible-name = Espectro de áudio ao vivo
volume-accessible-name = Volume
standalone-controls-accessible-name = Controles de reprodução
unknown-artist = Artista desconhecido

preferences-general = Geral
preferences-opening = Abertura de arquivos
preferences-open-mode = Ação padrão
preferences-open-mode-description = Para arquivos abertos a partir de outros apps ou soltos em uma janela
open-mode-replace = Substituir lista de reprodução
open-mode-append = Adicionar à lista de reprodução
preferences-keep-in-background = Manter em segundo plano
preferences-keep-in-background-description = Abrir arquivos de outros apps sem trazer a janela para frente
preferences-global-shortcuts = Atalhos globais
global-shortcuts-connecting = Verificando suporte a atalhos globais…
global-shortcuts-ready = Controle a reprodução com teclas que funcionam em qualquer app.
global-shortcuts-fixed = As teclas de reprodução são definidas nas configurações do sistema.
global-shortcuts-declined = Os atalhos globais foram recusados. Permita-os nas configurações do sistema e tente novamente.
global-shortcuts-unavailable = Atalhos globais não estão disponíveis neste sistema.
global-shortcuts-not-set = Não definido
global-shortcut-play = Reproduzir / Reiniciar
global-shortcut-pause = Pausar / Retomar

shortcut-section-playback = Reprodução
shortcut-section-playlist = Lista de reprodução
shortcut-play-pause = Reproduzir / Pausar
shortcut-seek-forward = Avançar
shortcut-seek-backward = Retroceder
shortcut-volume-up = Aumentar volume
shortcut-volume-down = Diminuir volume
shortcut-cycle-repeat = Alternar modo de repetição
shortcut-toggle-playlist = Mostrar / Ocultar lista de reprodução
shortcut-detach-playlist = Destacar / Acoplar lista de reprodução
shortcut-select-previous = Selecionar faixa anterior
shortcut-select-next = Selecionar próxima faixa
shortcut-play-selected = Reproduzir faixa selecionada
shortcut-move-selected-up = Mover faixas selecionadas para cima
shortcut-move-selected-down = Mover faixas selecionadas para baixo
shortcut-remove-selected = Remover faixas selecionadas

toast-no-audio-found = Nenhum arquivo de áudio compatível encontrado
toast-cannot-open = Não é possível reproduzir “{ $name }”: { $error }
toast-cannot-choose = Não é possível abrir o seletor de arquivos: { $error }
toast-cannot-configure-shortcuts = Não é possível configurar atalhos globais: { $error }
toast-global-shortcuts-still-declined = Os atalhos globais ainda estão recusados. Permita-os primeiro nas configurações do sistema.
toast-playlist-cleared = Lista de reprodução limpa
toast-playlist-replaced = Lista de reprodução substituída

confirm-clear-playlist-title = Limpar lista de reprodução?
confirm-clear-playlist-body =
    { $count ->
        [one] Remover { $count } faixa da lista de reprodução? A reprodução será interrompida. Você pode desfazer antes de sair.
       *[other] Remover { $count } faixas da lista de reprodução? A reprodução será interrompida. Você pode desfazer antes de sair.
    }
confirm-remove-tracks-title =
    { $count ->
        [one] Remover { $count } faixa?
       *[other] Remover { $count } faixas?
    }
confirm-remove-tracks-body =
    { $count ->
        [one] Remover { $count } faixa selecionada da lista de reprodução? Você pode desfazer antes de sair.
       *[other] Remover { $count } faixas selecionadas da lista de reprodução? Você pode desfazer antes de sair.
    }
confirm-replace-playlist-title = Substituir lista de reprodução?
confirm-replace-playlist-body =
    { $count ->
        [one] Substituir { $count } faixa da lista de reprodução? Você pode desfazer antes de sair.
       *[other] Substituir as { $count } faixas da lista de reprodução? Você pode desfazer antes de sair.
    }
