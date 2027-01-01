# Link against Fedora's shared libopus by dropping opusic-sys's bundled default.
%bcond system_opus 1

%global app_id org.hexmoss.Pulse
# Line-table debuginfo preserves -debuginfo/-debugsource packages with half the link memory.
%global rustflags_debuginfo 1

Name:           pulse
# The release workflow and Copr set Version to the tag they build.
Version:        0.7.1
Release:        1%{?dist}
Summary:        Play audio

# Own crate: GPL-3.0-or-later.
# Statically linked dependency breakdown is installed in LICENSE.dependencies.
License:        (0BSD OR Apache-2.0 OR MIT) AND Apache-2.0 AND (Apache-2.0 OR Apache-2.0 WITH LLVM-exception OR MIT) AND (Apache-2.0 OR GPL-2.0-only) AND (Apache-2.0 OR ISC OR MIT) AND (Apache-2.0 OR MIT) AND (Apache-2.0 OR MIT OR Zlib) AND BSD-2-Clause AND BSD-3-Clause AND GPL-3.0-or-later AND ISC AND MIT AND (MIT OR Unlicense) AND MPL-2.0 AND Unicode-3.0 AND Zlib
URL:            https://github.com/hexmoss-dev/pulse
Source0:        %{url}/archive/refs/tags/v%{version}.tar.gz#/%{name}-%{version}.tar.gz
# Offline vendored crate sources produced for each tagged release.
Source1:        %{url}/releases/download/v%{version}/%{name}-%{version}-vendor.tar.xz

# Matches the architectures supported by the meridian runtime packages.
ExclusiveArch:  x86_64 aarch64 riscv64

BuildRequires:  appstream
BuildRequires:  cargo-rpm-macros >= 24
BuildRequires:  clang-devel
BuildRequires:  desktop-file-utils
BuildRequires:  gcc
BuildRequires:  rust >= 1.92
BuildRequires:  pkgconfig(fontconfig)
BuildRequires:  pkgconfig(libpipewire-0.3)
BuildRequires:  pkgconfig(libspa-0.2)
BuildRequires:  pkgconfig(wayland-client)
BuildRequires:  pkgconfig(xkbcommon)
%if %{with system_opus}
BuildRequires:  pkgconfig(opus) >= 1.5.0
BuildRequires:  python3
%else
BuildRequires:  cmake
%endif

# Pulse runs in a meridian session with PipeWire audio output and Vulkan rendering.
Requires:       meridian
Requires:       meridian-picture-loader%{?_isa}
Requires:       pipewire-libs%{?_isa}
Requires:       vulkan-loader%{?_isa}
Requires:       hicolor-icon-theme

%description
Pulse is the audio player of the Meridian desktop, written in Rust. Open audio
files or folders, arrange a queue that persists across restarts, and listen with
a live frequency spectrum above an interactive whole-track waveform seek bar.

Pulse plays MP3, FLAC, Ogg Vorbis, Opus, AAC, ALAC, WAV, M4A, and Matroska audio
directly through PipeWire, reads embedded tags and cover art, caches track
waveforms on disk, and publishes playback controls over MPRIS2.

%prep
%autosetup -n %{name}-%{version} -b 1
%cargo_prep -v vendor
# Upstream crates occasionally ship executable source files whose #![...]
# attributes trip brp-mangle-shebangs when copied into debugsource.
find vendor -type f \( -name '*.rs' -o -name '*.c' -o -name '*.h' \) -perm /111 -exec chmod -x {} +
%if %{with system_opus}
# opus 0.4 enables opusic-sys's bundled default unconditionally; drop it and
# remove the bundled C tree so pkg-config resolves Fedora's shared libopus.
python3 - <<'PY'
import glob, hashlib, json, pathlib, shutil
manifests = sorted(glob.glob("vendor/opusic-sys*/Cargo.toml"))
if not manifests:
    raise SystemExit("no vendored opusic-sys crate found")
for manifest_str in manifests:
    manifest = pathlib.Path(manifest_str)
    original = manifest.read_text(encoding="utf-8")
    updated = original.replace('default = ["bundled"]', "default = []", 1)
    if updated == original:
        raise SystemExit(f"expected bundled default feature in {manifest}")
    manifest.write_text(updated, encoding="utf-8")
    bundled_dir = manifest.parent / "opus"
    if bundled_dir.is_dir():
        shutil.rmtree(bundled_dir)
    checksum_path = manifest.parent / ".cargo-checksum.json"
    checksum = json.loads(checksum_path.read_text(encoding="utf-8"))
    files = {k: v for k, v in checksum["files"].items() if not k.startswith("opus/")}
    files["Cargo.toml"] = hashlib.sha256(updated.encode("utf-8")).hexdigest()
    checksum["files"] = files
    checksum_path.write_text(json.dumps(checksum, separators=(",", ":")), encoding="utf-8")
PY
%endif

%build
%{cargo_build}

%cargo_license_summary
%{cargo_license} > LICENSE.dependencies
%cargo_vendor_manifest
chmod 0644 LICENSE.dependencies cargo-vendor.txt

%install
install -Dpm 0755 target/rpm/pulse %{buildroot}%{_bindir}/pulse

install -Dpm 0644 data/%{app_id}.desktop \
  %{buildroot}%{_datadir}/applications/%{app_id}.desktop
install -Dpm 0644 data/spiral/item-menu/%{app_id}-replace.desktop \
  %{buildroot}%{_datadir}/spiral/item-menu/%{app_id}-replace.desktop
install -Dpm 0644 data/spiral/item-menu/%{app_id}-append.desktop \
  %{buildroot}%{_datadir}/spiral/item-menu/%{app_id}-append.desktop
install -Dpm 0644 data/%{app_id}.metainfo.xml \
  %{buildroot}%{_metainfodir}/%{app_id}.metainfo.xml
install -Dpm 0644 data/icons/hicolor/scalable/apps/%{app_id}.svg \
  %{buildroot}%{_datadir}/icons/hicolor/scalable/apps/%{app_id}.svg
install -Dpm 0644 data/icons/hicolor/symbolic/apps/%{app_id}-symbolic.svg \
  %{buildroot}%{_datadir}/icons/hicolor/symbolic/apps/%{app_id}-symbolic.svg

# English strings are compiled in; tag runtime Fluent catalogs with %%lang.
: > %{name}.lang
for catalog in locale/*/pulse.ftl; do
  lang=$(basename "$(dirname "$catalog")")
  [ "$lang" = "en-US" ] && continue
  rpm_lang="${lang//-/_}"
  install -Dpm 0644 "$catalog" "%{buildroot}%{_datadir}/locale/${lang}/pulse.ftl"
  echo "%%lang(${rpm_lang}) %{_datadir}/locale/${lang}/pulse.ftl" >> %{name}.lang
done
sort -u -o %{name}.lang %{name}.lang
# Clear inherited setgid or default ACL bits on staged directories.
find %{buildroot} -type d -exec chmod 00755 {} +

%check
desktop-file-validate %{buildroot}%{_datadir}/applications/%{app_id}.desktop
desktop-file-validate %{buildroot}%{_datadir}/spiral/item-menu/%{app_id}-replace.desktop
desktop-file-validate %{buildroot}%{_datadir}/spiral/item-menu/%{app_id}-append.desktop
appstreamcli validate --no-net --pedantic %{buildroot}%{_metainfodir}/%{app_id}.metainfo.xml
test -x %{buildroot}%{_bindir}/pulse

%files -f %{name}.lang
%license LICENSE
%license LICENSE.dependencies
%license cargo-vendor.txt
%doc README.md docs
%{_bindir}/pulse
%{_datadir}/applications/%{app_id}.desktop
%dir %{_datadir}/spiral
%dir %{_datadir}/spiral/item-menu
%{_datadir}/spiral/item-menu/%{app_id}-replace.desktop
%{_datadir}/spiral/item-menu/%{app_id}-append.desktop
%{_metainfodir}/%{app_id}.metainfo.xml
%{_datadir}/icons/hicolor/scalable/apps/%{app_id}.svg
%{_datadir}/icons/hicolor/symbolic/apps/%{app_id}-symbolic.svg

%changelog
* Fri Jan 01 2027 sachesi <xsachesi@pm.me> - 0.7.1-1
- Build against meridian-toolkit, meridian-media, and meridian crates 0.12.1
- Add openSUSE OBS and Arch AUR packaging

* Wed Dec 30 2026 sachesi <xsachesi@pm.me> - 0.7.0-1
- Keep declined global shortcuts sessions open to configure or retry from Preferences
- Disable single-track previous and next stepping and clear playlist selection on manual track switches
- Build against meridian-toolkit and meridian-media 0.11.2

* Wed Dec 30 2026 sachesi <xsachesi@pm.me> - 0.6.1-1
- Add global shortcuts for timeline seeking and volume control with held-key repeat
- Keep paused or stopped playback inactive on manual track switches and pause on active Play / Restart
- Recapture application screenshots and build against meridian-toolkit and meridian-media 0.11.1

* Wed Dec 30 2026 sachesi <xsachesi@pm.me> - 0.6.0-1
- Publish File, Playback, Playlist, and View menus to the global menu bar with Preferences in the application menu
- Reconnect global shortcuts across portal restarts, display active triggers in Preferences, and use discrete playback transitions
- Build against meridian-toolkit and meridian-media 0.11.0 with zbus 6.11

* Tue Dec 29 2026 sachesi <xsachesi@pm.me> - 0.5.0-1
- Add jump-to-current-track button, 1-based playlist track numbers, and active stop-after button indicator
- Activate and monitor the global shortcuts portal, preserve seek and reopened-output playback position, and enforce MPRIS and regular-file bounds
- Register audio/matroska and audio/vnd.wave MIME types and build against meridian 0.10.0 and zbus 6.9

* Sat Dec 26 2026 sachesi <xsachesi@pm.me> - 0.4.0-1
- Add compact player deck, detachable playlist, and standalone playlist mode
- Add queue undo, multi-select, virtualized reordering, and global shortcuts
- Confirm destructive playlist actions and build against meridian 0.9.0

* Thu Dec 24 2026 sachesi <xsachesi@pm.me> - 0.3.2-1
- Build against meridian-toolkit and meridian-media 0.8.3

* Thu Dec 24 2026 sachesi <xsachesi@pm.me> - 0.3.1-1
- Add Russian translations to the desktop entry
- Build against meridian-toolkit and meridian-media 0.8.2

* Thu Dec 24 2026 sachesi <xsachesi@pm.me> - 0.3.0-1
- Read all metadata revisions when probing audio tracks
- Switch application ID to org.hexmoss.Pulse and show the localized Audio Player name
- Build against meridian-toolkit and meridian-media 0.8.1

* Tue Dec 22 2026 sachesi <xsachesi@pm.me> - 0.2.0-1
- Release 0.2.0 against meridian-toolkit and meridian-media 0.7.0 crates
- Drop duplicate queue toggle, scroll queue flush, add Russian catalog, and adopt satin icon

* Fri Dec 18 2026 sachesi <xsachesi@pm.me> - 0.1.3-1
- Release 0.1.3 against meridian-toolkit and meridian-media 0.6.1 crates
- Handle MPRIS Raise requests and use active toggle styling on queue and transport buttons

* Thu Dec 17 2026 sachesi <xsachesi@pm.me> - 0.1.2-1
- Release 0.1.2 against meridian-toolkit and meridian-media 0.6.0 crates

* Thu Dec 17 2026 sachesi <xsachesi@pm.me> - 0.1.1-1
- Release 0.1.1: skip discarded pre-target audio frames during seek and resume

* Thu Dec 17 2026 sachesi <xsachesi@pm.me> - 0.1.0-1
- Initial standalone Fedora package for Pulse under io.github.meridian_de.pulse
- Build with cargo-rpm-macros against Meridian crates and Fluent catalogs
