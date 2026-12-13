%global app_id io.github.meridian_de.pulse

Name:           pulse
# The release workflow sets Version to the tag it builds.
Version:        0.1.0
Release:        1%{?dist}
Summary:        Play audio

# Own crate: GPL-3.0-or-later.
# Statically linked dependency breakdown is installed in LICENSE.dependencies.
License:        (0BSD OR Apache-2.0 OR MIT) AND Apache-2.0 AND (Apache-2.0 OR Apache-2.0 WITH LLVM-exception OR MIT) AND (Apache-2.0 OR GPL-2.0-only) AND (Apache-2.0 OR MIT) AND (Apache-2.0 OR MIT OR Zlib) AND BSD-2-Clause AND BSD-3-Clause AND GPL-3.0-or-later AND ISC AND MIT AND (MIT OR Unlicense) AND MPL-2.0 AND Unicode-3.0 AND Zlib
URL:            https://github.com/meridian-de/pulse
Source0:        %{url}/archive/refs/tags/v%{version}.tar.gz#/%{name}-%{version}.tar.gz
# Offline vendored crate sources produced for each tagged release.
Source1:        %{url}/releases/download/v%{version}/%{name}-%{version}-vendor.tar.xz

# Matches the architectures supported by the meridian runtime packages.
ExclusiveArch:  x86_64 aarch64 riscv64

BuildRequires:  appstream
BuildRequires:  cargo-rpm-macros >= 24
BuildRequires:  clang-devel
BuildRequires:  cmake
BuildRequires:  desktop-file-utils
BuildRequires:  gcc
BuildRequires:  rust >= 1.92
BuildRequires:  pkgconfig(fontconfig)
BuildRequires:  pkgconfig(libpipewire-0.3)
BuildRequires:  pkgconfig(libspa-0.2)
BuildRequires:  pkgconfig(opus)
BuildRequires:  pkgconfig(wayland-client)
BuildRequires:  pkgconfig(xkbcommon)

# Pulse runs in a meridian session with PipeWire audio output and Vulkan rendering.
Requires:       meridian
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

%build
# Limit concurrent thin-LTO debuginfo=2 rustc links to fit builder memory.
# Export RPM_BUILD_NCPUS explicitly because RPM 6 expands %%{_smp_mflags} to it.
%constrain_build -m 8192
export RPM_BUILD_NCPUS="%{_smp_build_ncpus}"
%{cargo_build}

%cargo_license_summary
%{cargo_license} > LICENSE.dependencies
%cargo_vendor_manifest
chmod 0644 LICENSE.dependencies cargo-vendor.txt

%install
install -Dpm 0755 target/rpm/pulse %{buildroot}%{_bindir}/pulse

install -Dpm 0644 data/%{app_id}.desktop \
  %{buildroot}%{_datadir}/applications/%{app_id}.desktop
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
  install -Dpm 0644 "$catalog" "%{buildroot}%{_datadir}/locale/${lang}/pulse.ftl"
  echo "%%lang(${lang}) %{_datadir}/locale/${lang}/pulse.ftl" >> %{name}.lang
done
sort -u -o %{name}.lang %{name}.lang
# Clear inherited setgid or default ACL bits on staged directories.
find %{buildroot} -type d -exec chmod 00755 {} +

%check
desktop-file-validate %{buildroot}%{_datadir}/applications/%{app_id}.desktop
appstreamcli validate --no-net --pedantic %{buildroot}%{_metainfodir}/%{app_id}.metainfo.xml
test -x %{buildroot}%{_bindir}/pulse

%files -f %{name}.lang
%license LICENSE
%license LICENSE.dependencies
%license cargo-vendor.txt
%doc README.md
%{_bindir}/pulse
%{_datadir}/applications/%{app_id}.desktop
%{_metainfodir}/%{app_id}.metainfo.xml
%{_datadir}/icons/hicolor/scalable/apps/%{app_id}.svg
%{_datadir}/icons/hicolor/symbolic/apps/%{app_id}-symbolic.svg

%changelog
* Sun Dec 13 2026 sachesi <xsachesi@pm.me> - 0.1.0-1
- Initial standalone Fedora package for Pulse under io.github.meridian_de.pulse
- Build with cargo-rpm-macros against Meridian 0.2.1 crates and Fluent catalogs
