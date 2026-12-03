//! The bridge thread: owns the sockets, reads the trackers, talks to
//! VRChat, 100 times a second. The UI only reads [`Status`].

use crate::settings::Settings;
use rsf_core::avatar::Avatar;
use rsf_core::bfr;
use rsf_core::bridge::{Bridge, Source};
use rsf_core::tracking::Tracking;
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tracing::{info, warn};

/// What the UI shows.
#[derive(Clone, Debug, Default)]
pub struct Status {
    pub source: Option<Source>,
    /// Which source drives the eyes and which the face.
    pub eye_source: Option<Source>,
    pub face_source: Option<Source>,
    /// Every source that is sending, in use or not.
    pub sending: Vec<Source>,
    /// The Steam Frame's name while its link is up.
    pub frame: Option<String>,
    /// VRChat's OSCQuery was found.
    pub vrchat: bool,
    pub avatar: Option<String>,
    pub mode: Option<&'static str>,
    pub driven: usize,
    pub afk: bool,
    pub tracking: Tracking,
    /// Things the user should fix ("port 6767 is taken: is VRCFaceTracking running?").
    pub problems: Vec<String>,
    /// Per-source problems and setup hints, shown on the Sources cards.
    pub notes: Vec<(Source, String)>,
    /// The live source sends face expressions (not only eyes).
    pub face: bool,
}

pub type Shared = Arc<Mutex<Status>>;

fn bind(port: u16, what: &str, problems: &mut Vec<String>) -> Option<UdpSocket> {
    match UdpSocket::bind((Ipv4Addr::UNSPECIFIED, port)) {
        Ok(s) => {
            let _ = s.set_nonblocking(true);
            Some(s)
        }
        Err(e) => {
            warn!("{what}: binding UDP {port}: {e}");
            problems.push(crate::porttaken::message(what, port));
            None
        }
    }
}

/// Start the bridge on its own thread. Stops when `stop` is set.
pub fn spawn(
    settings: Settings,
    status: Shared,
    stop: Arc<AtomicBool>,
) -> std::thread::JoinHandle<()> {
    std::thread::Builder::new()
        .name("bridge".into())
        .spawn(move || run(settings, status, stop))
        .expect("spawning the bridge thread")
}

fn run(settings: Settings, status: Shared, stop: Arc<AtomicBool>) {
    let mut problems = Vec::new();
    let frame_sock = settings
        .sources
        .frame
        .then(|| bind(bfr::PORT, "Steam Frame link", &mut problems))
        .flatten();
    if let Some(s) = &frame_sock {
        let _ = s.set_broadcast(true);
    }
    let babble_sock = settings
        .sources
        .babble_osc
        .then(|| bind(settings.sources.babble_port, "Babble OSC", &mut problems))
        .flatten();
    let vrchat_in = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).ok();
    if let Some(s) = &vrchat_in {
        let _ = s.set_nonblocking(true);
    }
    let out = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("a local UDP socket");
    let vrchat_out = SocketAddr::from((Ipv4Addr::LOCALHOST, settings.vrchat_port));
    let oscq = vrchat_in.as_ref().and_then(|s| {
        rsf_vrchat::OscQuery::start(s.local_addr().ok()?.port())
            .map_err(|e| warn!("OSCQuery: {e:#}"))
            .ok()
    });
    let config_dir = rsf_vrchat::config_dir();
    let mut beyond = crate::memmap::Beyond::default();
    // Bigscreen's client only exists (and shares memory) on Windows.
    let beyond_on = cfg!(windows) && settings.sources.beyond;
    let mut more = crate::more::More::new(&settings.sources);
    let mut last_notes = Instant::now() - Duration::from_secs(10);
    let mut notes = Vec::new();

    let mid = format!("rsft-{:08x}", std::process::id());
    let mut link = bfr::Link::new(mid, "RSFaceTracking");
    let mut bridge = Bridge::default();
    bridge.smoother = rsf_core::smooth::EyeSmoother::new(settings.smoothing);
    bridge.face_smoother = rsf_core::smooth::FaceSmoother::new(settings.face_smoothing);
    bridge.want_eyes = settings.eye_source;
    bridge.want_face = settings.face_source;
    bridge.gaze_gain = settings.eye_movement as f32 / 100.0;
    let (avatar_tx, avatar_rx) = mpsc::channel::<Avatar>();
    // Polling VRChat for the avatar id: answers, one poll at a time.
    let (id_tx, id_rx) = mpsc::channel::<String>();
    let polling = Arc::new(AtomicBool::new(false));
    let mut last_poll = Instant::now() - Duration::from_secs(10);
    // The avatar we last asked for, and when (a failed read retries).
    let mut asked: Option<(String, Instant)> = None;
    let mut found_vrchat = false;
    let mut last_live = (None, None);
    let mut last_config_check = Instant::now() - Duration::from_secs(10);
    let mut last_query = Instant::now() - Duration::from_secs(10);
    let t0 = Instant::now();
    let mut buf = vec![0u8; 65536];
    info!(
        "bridge running: Frame link {}, Babble OSC {}, Beyond {}",
        frame_sock.is_some(),
        babble_sock.is_some(),
        beyond_on
    );

    while !stop.load(Ordering::Relaxed) {
        let tick_start = Instant::now();
        let now = t0.elapsed().as_secs_f64();

        // ── Steam Frame (Babble Frame Runtime link).
        if let Some(s) = &frame_sock {
            if link.session.is_none() && last_query.elapsed() > Duration::from_secs(5) {
                last_query = Instant::now();
                let _ = s.send_to(&link.query(), (Ipv4Addr::BROADCAST, bfr::PORT));
            }
            while let Ok((n, from)) = s.recv_from(&mut buf) {
                let step = link.on_datagram(from, &buf[..n], now);
                for (to, bytes) in &step.replies {
                    let _ = s.send_to(bytes, to);
                }
                if let Some(name) = &step.connected {
                    info!("Steam Frame connected: {name}");
                }
                apply_babble(&mut bridge, Source::Frame, &step.data, now);
                if step.ended {
                    info!("Steam Frame link ended");
                }
            }
            if link.tick(now).ended {
                info!("Steam Frame went quiet");
            }
        }

        // ── Babble OSC (desktop Baballonia, or the Frame's OSC output).
        if let Some(s) = &babble_sock {
            while let Ok((n, _)) = s.recv_from(&mut buf) {
                let msgs = rsf_osc::decode(&buf[..n]);
                apply_babble(&mut bridge, Source::BabbleOsc, &msgs, now);
            }
        }

        // ── Bigscreen Beyond 2e (shared memory).
        if beyond_on {
            if let Some(block) = beyond.read(now) {
                bridge.read(Source::Beyond, now, |t| rsf_core::tracking::Touched {
                    eyes: rsf_core::beyond::apply(t, &block),
                    face: false,
                });
            }
        }

        // ── Every other headset (Quest, PICO, HTC, PS VR2, Pimax, Varjo, ETVR).
        more.poll(&mut bridge, now);
        if last_notes.elapsed() > Duration::from_millis(500) {
            last_notes = Instant::now();
            notes = more.notes();
        }

        // ── VRChat: who's the avatar?
        if let Some(s) = &vrchat_in {
            while let Ok((n, _)) = s.recv_from(&mut buf) {
                for m in rsf_osc::decode(&buf[..n]) {
                    if let Some(id) = bridge.from_vrchat(&m) {
                        info!("avatar changed to {id}");
                        start_fetch(
                            oscq.as_ref().and_then(|q| q.vrchat()),
                            config_dir.clone(),
                            Some(id),
                            &avatar_tx,
                        );
                    }
                }
            }
        }
        let vrchat_at = oscq.as_ref().and_then(|q| q.vrchat());
        if let Some(at) = vrchat_at {
            if last_poll.elapsed() > Duration::from_secs(3) && !polling.swap(true, Ordering::AcqRel)
            {
                last_poll = Instant::now();
                let (tx, busy) = (id_tx.clone(), polling.clone());
                std::thread::spawn(move || {
                    if let Ok(id) = rsf_vrchat::current_avatar_id(at) {
                        let _ = tx.send(id);
                    }
                    busy.store(false, Ordering::Release);
                });
            }
        }
        while let Ok(id) = id_rx.try_recv() {
            let have = bridge.avatar.as_ref().is_some_and(|a| a.id == id);
            let pending = asked
                .as_ref()
                .is_some_and(|(a, t)| *a == id && t.elapsed() < Duration::from_secs(10));
            if !have && !pending {
                info!("VRChat is on avatar {id}: reading it");
                asked = Some((id.clone(), Instant::now()));
                start_fetch(vrchat_at, config_dir.clone(), Some(id), &avatar_tx);
            }
        }
        if vrchat_at.is_some() != found_vrchat {
            found_vrchat = vrchat_at.is_some();
            if found_vrchat {
                start_fetch(vrchat_at, config_dir.clone(), None, &avatar_tx);
            }
        }
        // No OSCQuery: follow the avatar config file VRChat wrote last.
        if !found_vrchat && last_config_check.elapsed() > Duration::from_secs(3) {
            last_config_check = Instant::now();
            if let Some(dir) = &config_dir {
                if let Some(a) = rsf_vrchat::config_avatar(dir, None) {
                    if bridge.avatar.as_ref().map(|b| &b.id) != Some(&a.id) {
                        bridge.set_avatar(a);
                    }
                }
            }
        }
        while let Ok(a) = avatar_rx.try_recv() {
            bridge.set_avatar(a);
        }

        // ── Out to VRChat.
        let msgs = bridge.tick(now);
        for packet in rsf_osc::encode_bundles(&msgs, 1400) {
            let _ = out.send_to(&packet, vrchat_out);
        }

        let live = (bridge.eyes, bridge.face);
        if live != last_live {
            info!("tracking: eyes from {:?}, face from {:?}", live.0, live.1);
            last_live = live;
        }
        if let Ok(mut st) = status.lock() {
            st.source = live.0.or(live.1);
            st.eye_source = live.0;
            st.face_source = live.1;
            st.sending = bridge.sending();
            st.frame = link.session.as_ref().map(|s| s.name.clone());
            st.vrchat = found_vrchat;
            st.avatar = bridge.avatar.as_ref().map(|a| {
                if a.name.is_empty() {
                    a.id.clone()
                } else {
                    a.name.clone()
                }
            });
            st.mode = bridge.plan().map(|p| p.mode());
            st.driven = bridge.plan().map(|p| p.driven()).unwrap_or(0);
            st.afk = bridge.afk;
            // What VRChat gets: after eye and face smoothing.
            st.tracking = bridge.calm.clone();
            st.problems = problems.clone();
            st.notes = notes.clone();
            st.face = live.1.is_some();
        }

        // 100 Hz.
        if let Some(rest) = Duration::from_millis(10).checked_sub(tick_start.elapsed()) {
            std::thread::sleep(rest);
        }
    }

    if let (Some(s), true) = (&frame_sock, link.session.is_some()) {
        let _ = s.send_to(&link.bye(), (Ipv4Addr::BROADCAST, bfr::PORT));
    }
    if let Some(q) = oscq {
        q.shutdown();
    }
    info!("bridge stopped");
}

fn apply_babble(bridge: &mut Bridge, source: Source, msgs: &[rsf_osc::Message], now: f64) {
    bridge.read(source, now, |t| {
        let mut touched = rsf_core::tracking::Touched::default();
        for m in msgs {
            touched |= rsf_core::babble::apply(t, m);
        }
        touched
    });
}

/// Read an avatar in the background (HTTP can take a moment).
fn start_fetch(
    vrchat: Option<SocketAddr>,
    config_dir: Option<std::path::PathBuf>,
    id: Option<String>,
    tx: &mpsc::Sender<Avatar>,
) {
    let tx = tx.clone();
    std::thread::spawn(move || {
        let got = match vrchat {
            Some(at) => rsf_vrchat::fetch_avatar(at)
                .map_err(|e| warn!("reading the avatar over OSCQuery: {e:#}"))
                .ok(),
            None => None,
        };
        let got = got.or_else(|| {
            config_dir
                .as_deref()
                .and_then(|d| rsf_vrchat::config_avatar(d, id.as_deref()))
        });
        if let Some(a) = got {
            let _ = tx.send(a);
        }
    });
}
