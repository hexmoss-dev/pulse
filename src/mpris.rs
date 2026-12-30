//! MPRIS2 (`org.mpris.MediaPlayer2` and `org.mpris.MediaPlayer2.Player`)
//! session D-Bus service under `org.mpris.MediaPlayer2.pulse`.

use std::{
    collections::HashMap,
    future::Future,
    path::PathBuf,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

use zbus::{ObjectPath, OwnedObjectPath, OwnedVariant, Variant, fdo, object_server::SignalEmitter};

use crate::queue::RepeatMode;

const MPRIS_PATH: &str = "/org/mpris/MediaPlayer2";
const PRIMARY_BUS_NAME: &str = "org.mpris.MediaPlayer2.pulse";
const APP_DESKTOP_ENTRY: &str = "org.hexmoss.Pulse";
/// Bounds D-Bus `OpenUri` payloads to normal local `file://` URI lengths.
const MAX_OPEN_URI_BYTES: usize = 4096;

/// Commands delivered from external MPRIS controllers (shell media controls,
/// lock screen, media keys) into the Pulse application loop.
#[derive(Debug, Clone)]
pub enum MprisCommand {
    Play,
    Pause,
    PlayPause,
    Stop,
    Next,
    Previous,
    SeekOffsetUs(i64),
    SetPosition(Duration),
    SetVolume(f32),
    SetShuffle(bool),
    SetRepeat(RepeatMode),
    OpenUri(String),
    Raise,
    Quit,
}

/// Playback lifecycle state shared between the UI and MPRIS.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PlaybackStatus {
    Playing,
    Paused,
    #[default]
    Stopped,
}

impl PlaybackStatus {
    fn as_mpris(self) -> &'static str {
        match self {
            Self::Playing => "Playing",
            Self::Paused => "Paused",
            Self::Stopped => "Stopped",
        }
    }
}

/// Snapshot of Pulse playback state exposed on D-Bus.
#[derive(Debug, Clone, PartialEq)]
pub struct MprisState {
    pub status: PlaybackStatus,
    pub track_id: u64,
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub cover_path: Option<PathBuf>,
    pub duration: Duration,
    pub effective_volume: f32,
    pub shuffle: bool,
    pub repeat: RepeatMode,
    pub can_go_next: bool,
    pub can_go_previous: bool,
}

impl Default for MprisState {
    fn default() -> Self {
        Self {
            status: PlaybackStatus::Stopped,
            track_id: 0,
            title: String::new(),
            artist: None,
            album: None,
            cover_path: None,
            duration: Duration::ZERO,
            effective_volume: 1.0,
            shuffle: false,
            repeat: RepeatMode::Off,
            can_go_next: false,
            can_go_previous: false,
        }
    }
}

impl MprisState {
    fn has_track(&self) -> bool {
        self.track_id != 0
    }

    fn playback_status(&self) -> &'static str {
        if self.has_track() {
            self.status.as_mpris()
        } else {
            "Stopped"
        }
    }

    fn object_path(&self) -> OwnedObjectPath {
        let path = if self.track_id == 0 {
            "/org/mpris/MediaPlayer2/TrackList/NoTrack".to_owned()
        } else {
            format!("/org/hexmoss/Pulse/track/{}", self.track_id)
        };
        OwnedObjectPath::try_from(path).expect("static MPRIS track path format is valid")
    }

    fn effective_volume(&self) -> f64 {
        f64::from(self.effective_volume.clamp(0.0, 1.0))
    }

    fn build_metadata(&self) -> HashMap<String, OwnedVariant> {
        let mut map = HashMap::new();
        map.insert("mpris:trackid".to_owned(), owned_value(self.object_path()));
        if !self.has_track() {
            return map;
        }
        let length_us = duration_to_us(self.duration);
        if length_us > 0 {
            map.insert("mpris:length".to_owned(), owned_value(length_us));
        }
        if !self.title.is_empty() {
            map.insert("xesam:title".to_owned(), owned_value(self.title.clone()));
        }
        if let Some(artist) = &self.artist {
            map.insert("xesam:artist".to_owned(), owned_value(vec![artist.clone()]));
        }
        if let Some(album) = &self.album {
            map.insert("xesam:album".to_owned(), owned_value(album.clone()));
        }
        if let Some(cover) = &self.cover_path {
            let uri = meridian_desktop::exec::uri_of_path(cover);
            map.insert("mpris:artUrl".to_owned(), owned_value(uri));
        }
        map
    }
}

struct SharedMpris {
    state: Mutex<MprisState>,
    position_us: AtomicU64,
    on_command: Box<dyn Fn(MprisCommand) + Send + Sync>,
    seeked_us: Mutex<Option<i64>>,
}

impl SharedMpris {
    fn snapshot(&self) -> MprisState {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn emit(&self, command: MprisCommand) {
        (self.on_command)(command);
    }
}

/// Active MPRIS2 registration on the user's session D-Bus.
pub struct MprisService {
    shared: Arc<SharedMpris>,
    wake: async_channel::Sender<()>,
    stop: Arc<AtomicBool>,
    task: Option<meridian_loop::Task>,
}

impl MprisService {
    fn spawn_with<F>(
        on_command: impl Fn(MprisCommand) + Send + Sync + 'static,
        build_future: impl FnOnce(Arc<SharedMpris>, async_channel::Receiver<()>, Arc<AtomicBool>) -> F,
    ) -> Self
    where
        F: Future<Output = ()> + 'static,
    {
        let shared = Arc::new(SharedMpris {
            state: Mutex::new(MprisState::default()),
            position_us: AtomicU64::new(0),
            on_command: Box::new(on_command),
            seeked_us: Mutex::new(None),
        });
        let (wake, rx) = async_channel::bounded::<()>(1);
        let stop = Arc::new(AtomicBool::new(false));
        let task =
            meridian_loop::Task::start(build_future(Arc::clone(&shared), rx, Arc::clone(&stop)));
        Self {
            shared,
            wake,
            stop,
            task: Some(task),
        }
    }

    /// Starts the MPRIS2 service on the active `meridian_loop`; silently no-ops
    /// when no session bus is available.
    pub fn start(on_command: impl Fn(MprisCommand) + Send + Sync + 'static) -> Self {
        Self::spawn_with(on_command, run_mpris_loop)
    }

    /// Starts the MPRIS2 service on an explicit D-Bus connection and bus name for headless tests.
    #[cfg(test)]
    pub fn start_on_connection(
        bus: zbus::Connection,
        bus_name: String,
        on_command: impl Fn(MprisCommand) + Send + Sync + 'static,
    ) -> Self {
        Self::spawn_with(on_command, move |shared, rx, stop| {
            run_mpris_on_bus(bus, Some(bus_name), shared, rx, stop)
        })
    }

    /// Inert MPRIS handle for headless tests.
    #[cfg(test)]
    pub fn disabled() -> Self {
        let shared = Arc::new(SharedMpris {
            state: Mutex::new(MprisState::default()),
            position_us: AtomicU64::new(0),
            on_command: Box::new(|_| {}),
            seeked_us: Mutex::new(None),
        });
        let (wake, _rx) = async_channel::bounded::<()>(1);
        Self {
            shared,
            wake,
            stop: Arc::new(AtomicBool::new(true)),
            task: None,
        }
    }

    /// Publishes an updated state snapshot and notifies D-Bus watchers of changes.
    pub fn update(&self, next: MprisState) {
        {
            let mut slot = self
                .shared
                .state
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if *slot == next {
                return;
            }
            *slot = next;
        }
        let _ = self.wake.try_send(());
    }

    /// Updates the live playback position exposed via MPRIS `Position`
    /// without waking the D-Bus signal loop (`emits_changed_signal = "false"`).
    pub fn set_position(&self, position: Duration) {
        let us = u64::try_from(position.as_micros()).unwrap_or(u64::MAX);
        self.shared.position_us.store(us, Ordering::Release);
    }

    /// Reads the currently published playback position in microseconds.
    #[cfg(test)]
    pub fn position_us(&self) -> i64 {
        i64::try_from(self.shared.position_us.load(Ordering::Acquire)).unwrap_or(i64::MAX)
    }

    /// Reads the latest MPRIS state snapshot published to D-Bus.
    #[cfg(test)]
    pub fn state(&self) -> MprisState {
        self.shared.snapshot()
    }

    /// Emits the MPRIS `Seeked` signal for `position`.
    pub fn notify_seeked(&self, position: Duration) {
        self.set_position(position);
        *self
            .shared
            .seeked_us
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(duration_to_us(position));
        let _ = self.wake.try_send(());
    }
}

impl Drop for MprisService {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.wake.close();
        self.task.take();
    }
}

struct RootIface {
    shared: Arc<SharedMpris>,
}

#[zbus::interface(name = "org.mpris.MediaPlayer2")]
impl RootIface {
    fn raise(&self) {
        self.shared.emit(MprisCommand::Raise);
    }

    fn quit(&self) {
        self.shared.emit(MprisCommand::Quit);
    }

    #[zbus(property)]
    #[expect(clippy::unused_self, reason = "zbus::interface requires &self")]
    fn can_quit(&self) -> bool {
        true
    }

    #[zbus(property)]
    #[expect(clippy::unused_self, reason = "zbus::interface requires &self")]
    fn can_raise(&self) -> bool {
        true
    }

    #[zbus(property)]
    #[expect(clippy::unused_self, reason = "zbus::interface requires &self")]
    fn has_track_list(&self) -> bool {
        false
    }

    #[zbus(property)]
    #[expect(clippy::unused_self, reason = "zbus::interface requires &self")]
    fn identity(&self) -> String {
        crate::tr!("app-title")
    }

    #[zbus(property)]
    #[expect(clippy::unused_self, reason = "zbus::interface requires &self")]
    fn desktop_entry(&self) -> &'static str {
        APP_DESKTOP_ENTRY
    }

    #[zbus(property)]
    #[expect(clippy::unused_self, reason = "zbus::interface requires &self")]
    fn supported_uri_schemes(&self) -> Vec<String> {
        vec!["file".to_owned()]
    }

    #[zbus(property)]
    #[expect(clippy::unused_self, reason = "zbus::interface requires &self")]
    fn supported_mime_types(&self) -> Vec<String> {
        [
            "audio/mpeg",
            "audio/flac",
            "audio/x-flac",
            "audio/ogg",
            "audio/x-vorbis+ogg",
            "audio/opus",
            "audio/mp4",
            "audio/aac",
            "audio/x-aac",
            "audio/x-wav",
            "audio/wav",
            "audio/x-matroska",
            "audio/webm",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect()
    }
}

struct PlayerIface {
    shared: Arc<SharedMpris>,
}

#[zbus::interface(name = "org.mpris.MediaPlayer2.Player")]
impl PlayerIface {
    fn next(&self) {
        self.shared.emit(MprisCommand::Next);
    }

    fn previous(&self) {
        self.shared.emit(MprisCommand::Previous);
    }

    fn pause(&self) {
        self.shared.emit(MprisCommand::Pause);
    }

    fn play_pause(&self) {
        self.shared.emit(MprisCommand::PlayPause);
    }

    fn stop(&self) {
        self.shared.emit(MprisCommand::Stop);
    }

    fn play(&self) {
        self.shared.emit(MprisCommand::Play);
    }

    fn seek(&self, offset: i64) {
        let current = self.shared.snapshot();
        if !current.has_track() || current.duration.is_zero() {
            return;
        }
        self.shared.emit(MprisCommand::SeekOffsetUs(offset));
    }

    #[expect(
        clippy::needless_pass_by_value,
        reason = "zbus::interface deserializes ObjectPath by value"
    )]
    fn set_position(&self, track_id: ObjectPath<'_>, position: i64) {
        let current = self.shared.snapshot();
        if !current.has_track()
            || current.duration.is_zero()
            || track_id.as_str() != current.object_path().as_str()
            || position < 0
        {
            return;
        }
        let target = Duration::from_micros(position as u64);
        if target > current.duration {
            return;
        }
        self.shared.emit(MprisCommand::SetPosition(target));
    }

    fn open_uri(&self, uri: &str) {
        if uri.len() > MAX_OPEN_URI_BYTES || uri.contains('\0') || !uri.starts_with("file://") {
            return;
        }
        self.shared.emit(MprisCommand::OpenUri(uri.to_owned()));
    }

    #[zbus(signal)]
    async fn seeked(emitter: &SignalEmitter<'_>, position: i64) -> zbus::Result<()>;

    #[zbus(property)]
    fn playback_status(&self) -> String {
        self.shared.snapshot().playback_status().to_owned()
    }

    #[zbus(property)]
    fn loop_status(&self) -> String {
        self.shared.snapshot().repeat.as_mpris().to_owned()
    }

    #[zbus(property)]
    fn set_loop_status(&self, status: &str) -> fdo::Result<()> {
        let repeat = RepeatMode::from_mpris(status)
            .ok_or_else(|| fdo::Error::InvalidArgs(format!("invalid LoopStatus {status}")))?;
        self.shared.emit(MprisCommand::SetRepeat(repeat));
        Ok(())
    }

    #[zbus(property)]
    #[expect(clippy::unused_self, reason = "zbus::interface requires &self")]
    fn rate(&self) -> f64 {
        1.0
    }

    #[zbus(property)]
    fn shuffle(&self) -> bool {
        self.shared.snapshot().shuffle
    }

    #[zbus(property)]
    fn set_shuffle(&self, shuffle: bool) {
        self.shared.emit(MprisCommand::SetShuffle(shuffle));
    }

    #[zbus(property)]
    fn metadata(&self) -> HashMap<String, OwnedVariant> {
        self.shared.snapshot().build_metadata()
    }

    #[zbus(property)]
    fn volume(&self) -> f64 {
        self.shared.snapshot().effective_volume()
    }

    #[zbus(property)]
    fn set_volume(&self, volume: f64) -> fdo::Result<()> {
        if !volume.is_finite() {
            return Err(fdo::Error::InvalidArgs(format!("invalid volume {volume}")));
        }
        self.shared
            .emit(MprisCommand::SetVolume(volume.clamp(0.0, 1.0) as f32));
        Ok(())
    }

    #[zbus(property(emits_changed_signal = "false"))]
    fn position(&self) -> i64 {
        i64::try_from(self.shared.position_us.load(Ordering::Acquire)).unwrap_or(i64::MAX)
    }

    #[zbus(property)]
    #[expect(clippy::unused_self, reason = "zbus::interface requires &self")]
    fn minimum_rate(&self) -> f64 {
        1.0
    }

    #[zbus(property)]
    #[expect(clippy::unused_self, reason = "zbus::interface requires &self")]
    fn maximum_rate(&self) -> f64 {
        1.0
    }

    #[zbus(property)]
    fn can_go_next(&self) -> bool {
        self.shared.snapshot().can_go_next
    }

    #[zbus(property)]
    fn can_go_previous(&self) -> bool {
        self.shared.snapshot().can_go_previous
    }

    #[zbus(property)]
    fn can_play(&self) -> bool {
        self.shared.snapshot().has_track()
    }

    #[zbus(property)]
    fn can_pause(&self) -> bool {
        self.shared.snapshot().has_track()
    }

    #[zbus(property)]
    fn can_seek(&self) -> bool {
        let state = self.shared.snapshot();
        state.has_track() && !state.duration.is_zero()
    }

    #[zbus(property)]
    #[expect(clippy::unused_self, reason = "zbus::interface requires &self")]
    fn can_control(&self) -> bool {
        true
    }
}

async fn run_mpris_loop(
    shared: Arc<SharedMpris>,
    rx: async_channel::Receiver<()>,
    stop: Arc<AtomicBool>,
) {
    let Ok(bus) = zbus::Connection::session().await else {
        tracing::debug!("session D-Bus unavailable; MPRIS disabled");
        return;
    };
    run_mpris_on_bus(bus, None, shared, rx, stop).await;
}

async fn run_mpris_on_bus(
    bus: zbus::Connection,
    requested_name: Option<String>,
    shared: Arc<SharedMpris>,
    rx: async_channel::Receiver<()>,
    stop: Arc<AtomicBool>,
) {
    let Some(bus_name) = register_interfaces(&bus, requested_name, &shared).await else {
        return;
    };
    let mut prev = shared.snapshot();
    while rx.recv().await.is_ok() {
        if stop.load(Ordering::Acquire) {
            break;
        }
        let next = shared.snapshot();
        let seeked = shared
            .seeked_us
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        emit_changes(&bus, &prev, &next, seeked).await;
        prev = next;
    }
    let _ = bus.release_name(bus_name.as_str()).await;
    let server = bus.object_server();
    let _ = server.remove::<PlayerIface, _>(MPRIS_PATH).await;
    let _ = server.remove::<RootIface, _>(MPRIS_PATH).await;
}

async fn register_interfaces(
    bus: &zbus::Connection,
    requested_name: Option<String>,
    shared: &Arc<SharedMpris>,
) -> Option<String> {
    let server = bus.object_server();
    if server
        .at(
            MPRIS_PATH,
            RootIface {
                shared: Arc::clone(shared),
            },
        )
        .await
        .is_err()
    {
        return None;
    }
    if server
        .at(
            MPRIS_PATH,
            PlayerIface {
                shared: Arc::clone(shared),
            },
        )
        .await
        .is_err()
    {
        let _ = server.remove::<RootIface, _>(MPRIS_PATH).await;
        return None;
    }
    if let Some(name) = requested_name {
        if bus.request_name(name.as_str()).await.is_ok() {
            return Some(name);
        }
    } else {
        let primary = PRIMARY_BUS_NAME.to_owned();
        if bus.request_name(primary.as_str()).await.is_ok() {
            return Some(primary);
        }
        let fallback = format!("{PRIMARY_BUS_NAME}.instance{}", std::process::id());
        if bus.request_name(fallback.as_str()).await.is_ok() {
            return Some(fallback);
        }
    }
    let _ = server.remove::<PlayerIface, _>(MPRIS_PATH).await;
    let _ = server.remove::<RootIface, _>(MPRIS_PATH).await;
    None
}

async fn emit_changes(
    bus: &zbus::Connection,
    prev: &MprisState,
    next: &MprisState,
    seeked: Option<i64>,
) {
    let Ok(iface) = bus
        .object_server()
        .interface::<_, PlayerIface>(MPRIS_PATH)
        .await
    else {
        return;
    };
    let guard = iface.get().await;
    let emitter = iface.signal_emitter();
    if prev.playback_status() != next.playback_status() {
        let _ = guard.playback_status_changed(emitter).await;
    }
    if prev.repeat != next.repeat {
        let _ = guard.loop_status_changed(emitter).await;
    }
    if prev.shuffle != next.shuffle {
        let _ = guard.shuffle_changed(emitter).await;
    }
    if prev.effective_volume().to_bits() != next.effective_volume().to_bits() {
        let _ = guard.volume_changed(emitter).await;
    }
    emit_capability_changes(&guard, emitter, prev, next).await;
    if metadata_changed(prev, next) {
        let _ = guard.metadata_changed(emitter).await;
    }
    if let Some(pos_us) = seeked {
        let _ = PlayerIface::seeked(emitter, pos_us).await;
    }
}

async fn emit_capability_changes(
    guard: &PlayerIface,
    emitter: &SignalEmitter<'_>,
    prev: &MprisState,
    next: &MprisState,
) {
    if prev.can_go_next != next.can_go_next {
        let _ = guard.can_go_next_changed(emitter).await;
    }
    if prev.can_go_previous != next.can_go_previous {
        let _ = guard.can_go_previous_changed(emitter).await;
    }
    if prev.has_track() != next.has_track() {
        let _ = guard.can_play_changed(emitter).await;
        let _ = guard.can_pause_changed(emitter).await;
    }
    let prev_seek = prev.has_track() && !prev.duration.is_zero();
    let next_seek = next.has_track() && !next.duration.is_zero();
    if prev_seek != next_seek {
        let _ = guard.can_seek_changed(emitter).await;
    }
}

fn metadata_changed(prev: &MprisState, next: &MprisState) -> bool {
    prev.track_id != next.track_id
        || prev.title != next.title
        || prev.artist != next.artist
        || prev.album != next.album
        || prev.cover_path != next.cover_path
        || prev.duration != next.duration
}

fn duration_to_us(duration: Duration) -> i64 {
    i64::try_from(duration.as_micros()).unwrap_or(i64::MAX)
}

fn owned_value<'a>(value: impl Into<Variant<'a>>) -> OwnedVariant {
    meridian_loop::bus::owned(value)
}

#[cfg(test)]
mod tests;
