# Contributing

Bugs and ideas go to the [issue tracker](https://github.com/meridian-de/pulse/issues).

Before a change goes in:

- `just check` and `just test` pass. CI runs both on Fedora 44, along with `rpmlint` on the Fedora spec and `cargo deny check` on dependencies, for every push and pull request.
- Commit messages follow [Conventional Commits](https://www.conventionalcommits.org/): `fix:`, `feat:`, `perf:`, `docs:`, and so on, with a subject that says what changed for someone using Pulse.
- Every string the user sees goes through `tr!` backed by Fluent catalogs in `locale/<lang>/pulse.ftl`. `just test` checks catalog parity and variable sets across languages, so a change that adds strings brings their translations along.
- Behavior described in `docs/` changes with the code that implements it.

## Where things are

    src/main.rs         application loop, shortcuts, menu, drag-and-drop, and state wiring
    src/ui.rs           player stage, waveform and spectrum views, queue panel, and drop halo
    src/engine.rs       PipeWire audio playback engine, seeking, and volume control
    src/decode.rs       Symphonia audio decoding helpers
    src/library.rs      audio extension matching, recursive folder traversal, and natural sorting
    src/metadata.rs     audio tag reading and embedded cover art extraction
    src/mpris.rs        org.mpris.MediaPlayer2.pulse D-Bus service
    src/queue.rs        queue state, shuffle and repeat logic, reordering, and XDG state persistence
    src/spectrum.rs     real-FFT frequency spectrum analyzer
    src/waveform.rs     background whole-track waveform computation and disk cache
    src/i18n.rs         Fluent catalog loading and the tr! macro
    src/tests.rs        unit and UI tests
    tests/catalog.rs    Fluent catalog key and variable parity checks

Pulse runs on `meridian-toolkit` and `meridian-media` with audio decoded through Symphonia and played over PipeWire. Waveforms are decoded once in the background and cached on disk; the live spectrum updates on the GPU while playing and stops when paused or hidden.

## Running

    just run [PATH...]  # debug build, uninstalled, with translations and icons from this tree
    just check          # rustfmt, clippy -D warnings, desktop and metainfo validation
    just test           # unit, UI, and catalog parity tests
    just deny           # advisories, licenses, and sources of dependencies
    just build          # release build
    just clean          # remove build artifacts

Warnings go to stderr; set `RUST_LOG=debug` for verbose logging.

## Localization

User-visible strings go through `tr!` from `src/i18n.rs`, backed by `meridian-i18n` and the Fluent catalogs in `locale/<lang>/pulse.ftl`. English (`locale/en-US/pulse.ftl`) is compiled into the binary as the fallback; other languages are loaded at runtime from `locale/<lang>/pulse.ftl` under the XDG data folders. Pass dynamic values as named variables so translations can reorder them, and pass numeric counts directly so Fluent selects plural forms. Desktop entry and AppStream metadata translations live inline in `data/io.github.meridian_de.pulse.desktop` and `data/io.github.meridian_de.pulse.metainfo.xml`.
