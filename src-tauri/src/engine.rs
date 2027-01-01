//! Le fil audio : micro -> traitement -> micro virtuel et retour casque.
use crate::devices::{self, com, Device};
use crate::stream::{pro_audio, Capture, Render};
use rtrb::{Producer, RingBuffer};
use rustavox_dsp::{Chain, Frame, Meters, Params, FRAME};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering::*};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Io {
    /// None = choix automatique.
    pub input: Option<String>,
    pub output: Option<String>,
    pub monitor: Option<String>,
    /// Ignore les effets que Windows ou le pilote ajoutent au micro.
    pub raw: bool,
    /// Ancien micro par défaut, à rétablir en quittant.
    pub previous_default: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Status {
    pub running: bool,
    pub error: Option<String>,
    pub input: Option<Device>,
    /// Micro virtuel tel que les autres applis le voient.
    pub virtual_mic: Option<Device>,
    pub has_cable: bool,
    pub latency_ms: f32,
    /// Part du temps disponible utilisée par le traitement, en %.
    pub load: f32,
    pub gaps: u32,
    pub ai: bool,
}

/// Essai enregistré, rejoué en boucle à la place du micro.
#[derive(Default)]
pub struct Take {
    pub data: Vec<f32>,
    pub want: usize,
    pub pos: usize,
}
pub const LIVE: u8 = 0;
pub const RECORD: u8 = 1;
pub const PLAY: u8 = 2;

pub struct Shared {
    params: Mutex<Params>,
    params_ver: AtomicU32,
    io: Mutex<Io>,
    io_ver: AtomicU32,
    pub meters: Mutex<Meters>,
    pub status: Mutex<Status>,
    pub monitor: AtomicBool,
    pub mode: AtomicU8,
    pub take: Mutex<Take>,
    /// Dernière lecture des spectres par l'interface.
    watched: Mutex<Option<Instant>>,
    quit: AtomicBool,
}

pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub struct Engine {
    pub shared: Arc<Shared>,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl Engine {
    pub fn start(params: Params, io: Io) -> Self {
        let shared = Arc::new(Shared {
            params: Mutex::new(params),
            params_ver: AtomicU32::new(0),
            io: Mutex::new(io),
            io_ver: AtomicU32::new(0),
            meters: Default::default(),
            status: Default::default(),
            monitor: AtomicBool::new(false),
            mode: AtomicU8::new(LIVE),
            take: Default::default(),
            watched: Default::default(),
            quit: AtomicBool::new(false),
        });
        let s = shared.clone();
        let thread = std::thread::Builder::new()
            .name("traitement".into())
            .spawn(move || {
                com();
                pro_audio();
                let mut chain = Chain::new(lock(&s.params).clone());
                lock(&s.status).ai = chain.has_max();
                while !s.quit.load(Relaxed) {
                    if let Err(e) = session(&s, &mut chain) {
                        let mut st = lock(&s.status);
                        st.running = false;
                        st.error = Some(e);
                        drop(st);
                        *lock(&s.meters) = Meters { input_db: -90.0, output_db: -90.0, voice_db: -90.0, ..Meters::default() };
                        let (t, v) = (Instant::now(), s.io_ver.load(Acquire));
                        while t.elapsed() < Duration::from_millis(1500) && s.io_ver.load(Acquire) == v && !s.quit.load(Relaxed) {
                            std::thread::sleep(Duration::from_millis(50));
                        }
                    }
                }
            })
            .ok();
        Self { shared, thread: Mutex::new(thread) }
    }
    pub fn stop(&self) {
        self.shared.quit.store(true, Relaxed);
        if let Some(t) = lock(&self.thread).take() {
            let _ = t.join();
        }
    }
    pub fn set_params(&self, p: Params) {
        *lock(&self.shared.params) = p;
        self.shared.params_ver.fetch_add(1, Release);
    }
    pub fn params(&self) -> Params {
        lock(&self.shared.params).clone()
    }
    pub fn io(&self) -> Io {
        lock(&self.shared.io).clone()
    }
    pub fn set_io(&self, io: Io) {
        let mut cur = lock(&self.shared.io);
        if *cur != io {
            *cur = io;
            self.shared.io_ver.fetch_add(1, Release);
        }
    }
    pub fn restart(&self) {
        self.shared.io_ver.fetch_add(1, Release);
    }
    pub fn meters(&self) -> Meters {
        *lock(&self.shared.watched) = Some(Instant::now());
        lock(&self.shared.meters).clone()
    }
    pub fn record(&self, secs: f32) {
        *lock(&self.shared.take) = Take { data: vec![], want: (secs * 48000.0) as usize, pos: 0 };
        self.shared.mode.store(RECORD, Release);
    }
}

struct Out {
    tx: Producer<f32>,
    render: Render,
}
fn output(id: &str) -> Out {
    let (tx, rx) = RingBuffer::new(19200);
    Out { tx, render: Render::open(id.into(), rx) }
}
impl Out {
    fn push(&mut self, f: &Frame) {
        for s in f {
            let _ = self.tx.push(*s);
        }
    }
}

fn session(s: &Shared, chain: &mut Chain) -> Result<(), String> {
    let ver = s.io_ver.load(Acquire);
    let io = lock(&s.io).clone();
    let devs = devices::all();
    let cable = devs.cable(io.output.as_deref());
    {
        let mut st = lock(&s.status);
        st.has_cable = cable.is_some();
        st.virtual_mic = cable.as_ref().and_then(|c| c.1.clone());
    }
    let mic = devs.microphone(io.input.as_deref(), io.previous_default.as_deref()).ok_or("Aucun micro branché")?;
    let cap = Capture::open(&mic.id, io.raw).map_err(|e| {
        // E_ACCESSDENIED : confidentialité Windows.
        if e.code().0 as u32 == 0x80070005 {
            "Windows bloque l'accès au micro (Paramètres > Confidentialité > Microphone)".to_string()
        } else {
            format!("Impossible d'ouvrir « {} » : {}", mic.name, e.message())
        }
    })?;
    let mut main = cable.as_ref().map(|(o, m)| {
        if o.cable {
            devices::unity_gain(&o.id);
            if let Some(m) = m {
                devices::unity_gain(&m.id);
            }
        }
        output(&o.id)
    });
    let mon_id = io
        .monitor
        .clone()
        .filter(|w| devs.outputs.iter().any(|d| d.id == *w))
        .or_else(|| devs.outputs.iter().find(|d| d.default).map(|d| d.id.clone()))
        // Jamais le câble : les autres s'entendraient en double.
        .filter(|w| cable.as_ref().map_or(true, |c| c.0.id != *w));
    let mut monitor: Option<Out> = None;
    {
        let mut st = lock(&s.status);
        st.running = true;
        st.error = None;
        st.input = Some(mic);
        st.gaps = 0;
    }

    // Essais : RUSTAVOX_ESSAI=voix.f32 rejoue un fichier (f32, mono, 48 kHz) à la place du micro.
    let fake: Vec<f32> = std::env::var_os("RUSTAVOX_ESSAI")
        .and_then(|p| std::fs::read(p).ok())
        .map(|b| b.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect())
        .unwrap_or_default();
    let mut fake_pos = 0;

    let mut pend: Vec<f32> = Vec::with_capacity(9600);
    let mut pver = s.params_ver.load(Acquire).wrapping_sub(1);
    let (mut load, mut n, mut idle) = (0f32, 0u32, 0);
    while !s.quit.load(Relaxed) && s.io_ver.load(Acquire) == ver {
        let v = s.params_ver.load(Acquire);
        if v != pver {
            pver = v;
            chain.set_params(lock(&s.params).clone());
        }
        if cap.read(&mut pend).map_err(|_| "Le micro a été débranché".to_string())? {
            idle = 0;
        } else {
            idle += 1;
            if idle > 15 {
                return Err("Le micro n'envoie plus de son".into());
            }
        }
        let mode = s.mode.load(Acquire);
        let listen = s.monitor.load(Relaxed) || mode == PLAY;
        if listen != monitor.is_some() {
            monitor = if listen { mon_id.as_deref().map(output) } else { None };
        }
        let mut used = 0;
        while pend.len() - used >= FRAME {
            let mut f: Frame = pend[used..used + FRAME].try_into().unwrap();
            used += FRAME;
            if fake.len() >= FRAME {
                for x in &mut f {
                    *x = fake[fake_pos];
                    fake_pos = (fake_pos + 1) % fake.len();
                }
            }
            if mode != LIVE {
                let mut t = lock(&s.take);
                if mode == RECORD {
                    t.data.extend_from_slice(&f);
                    if t.data.len() >= t.want {
                        // compare_exchange : l'utilisateur a pu annuler entre-temps.
                        let _ = s.mode.compare_exchange(RECORD, LIVE, AcqRel, Relaxed);
                    }
                } else if t.data.len() >= FRAME {
                    if t.pos + FRAME > t.data.len() {
                        t.pos = 0;
                    }
                    f.copy_from_slice(&t.data[t.pos..t.pos + FRAME]);
                    t.pos += FRAME;
                }
            }
            let t = Instant::now();
            chain.process(&mut f);
            load += 0.02 * (t.elapsed().as_secs_f32() * 10_000.0 - load);
            if let Some(o) = &mut main {
                // Pendant une réécoute, les autres n'entendent rien.
                o.push(if mode == PLAY { &[0.0; FRAME] } else { &f });
            }
            if let Some(o) = &mut monitor {
                o.push(&f);
            }
            n = n.wrapping_add(1);
            if n % 3 == 0 {
                if lock(&s.watched).is_some_and(|w| w.elapsed() < Duration::from_millis(500)) {
                    chain.update_spectrum();
                }
                if let Ok(mut m) = s.meters.try_lock() {
                    m.clone_from(&chain.meters);
                }
            }
            if n % 25 == 0 {
                let mut st = lock(&s.status);
                st.load = load;
                // Chaîne + réserve de dérive + tampons Windows d'entrée et de sortie.
                st.latency_ms = chain.latency_ms() + 20.0 + 20.0;
                st.gaps = main.as_ref().map_or(0, |o| o.render.gaps.load(Relaxed));
            }
        }
        pend.drain(..used);
        if main.as_ref().is_some_and(|o| o.render.failed.load(Relaxed)) {
            return Err("Le micro virtuel ne répond plus".into());
        }
        if monitor.as_ref().is_some_and(|o| o.render.failed.load(Relaxed)) {
            monitor = None;
            s.monitor.store(false, Relaxed);
            let _ = s.mode.compare_exchange(PLAY, LIVE, AcqRel, Relaxed);
        }
    }
    Ok(())
}
