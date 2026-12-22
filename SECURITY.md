# Security

Please report a vulnerability privately rather than in a public issue: through
[a private advisory](https://github.com/hexmoss-dev/pulse/security/advisories/new) on
GitHub, or by mail to sachesi <xsachesi@pm.me>. Say what you found, how to reproduce it,
and which version you ran; a fix is worked out with you before anything is published.

Only the latest release gets fixes.

## What counts

Pulse opens audio files, folders, and embedded cover art that anyone may have created,
caches waveforms on disk, and publishes playback state over MPRIS2. The parts where a
mistake matters most:

- Container, codec, tag, and cover-art decoding. A crafted audio file that causes code
  execution, crashes Pulse, or exhausts memory while decoding or computing waveforms is a
  vulnerability.
- State and cache writes under `~/.config` and `~/.cache`, which must stay inside Pulse's
  own directories and must not follow crafted links to overwrite other files.
- MPRIS2 control handling over the session bus, which should not crash Pulse or access
  files outside what the session permits.

A track that plays with glitches or missing tags is a bug; please file it as an ordinary
issue.
