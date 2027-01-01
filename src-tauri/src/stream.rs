//! Flux WASAPI partagés, 48 kHz, pilotés par événement.
use crate::devices::{by_id, com};
use rtrb::Consumer;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::*};
use std::sync::Arc;
use windows::core::{w, Interface, Result};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::Multimedia::WAVE_FORMAT_IEEE_FLOAT;
use windows::Win32::System::Com::CLSCTX_ALL;
use windows::Win32::System::Threading::*;

/// Passe le fil courant en priorité audio.
pub fn pro_audio() {
    let mut i = 0;
    unsafe {
        let _ = AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut i);
    }
}

struct Client {
    audio: IAudioClient,
    event: HANDLE,
}
impl Drop for Client {
    fn drop(&mut self) {
        unsafe {
            let _ = self.audio.Stop();
            let _ = CloseHandle(self.event);
        }
    }
}

fn open(id: &str, channels: u16, buffer_ms: i64, raw: bool) -> Result<Client> {
    unsafe {
        let audio: IAudioClient = by_id(id)?.Activate(CLSCTX_ALL, None)?;
        if raw {
            if let Ok(c2) = audio.cast::<IAudioClient2>() {
                let p = AudioClientProperties {
                    cbSize: size_of::<AudioClientProperties>() as u32,
                    bIsOffload: false.into(),
                    eCategory: AudioCategory_Other,
                    Options: AUDCLNT_STREAMOPTIONS_RAW,
                };
                let _ = c2.SetClientProperties(&p);
            }
        }
        let align = channels * 4;
        let f = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_IEEE_FLOAT as u16,
            nChannels: channels,
            nSamplesPerSec: 48000,
            nAvgBytesPerSec: 48000 * align as u32,
            nBlockAlign: align,
            wBitsPerSample: 32,
            cbSize: 0,
        };
        let flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        audio.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, buffer_ms * 10_000, 0, &f, None)?;
        let event = CreateEventW(None, false, false, None)?;
        let c = Client { audio, event };
        c.audio.SetEventHandle(event)?;
        Ok(c)
    }
}

pub struct Capture {
    c: Client,
    cap: IAudioCaptureClient,
}
impl Capture {
    pub fn open(id: &str, raw: bool) -> Result<Self> {
        // Certains pilotes refusent le mode brut : on retente sans.
        let c = match open(id, 1, 100, raw) {
            Err(_) if raw => open(id, 1, 100, false)?,
            r => r?,
        };
        unsafe {
            let cap = c.audio.GetService()?;
            c.audio.Start()?;
            Ok(Self { c, cap })
        }
    }
    /// Attend du son et l'ajoute à `out`. Ok(false) si rien n'est arrivé en 200 ms.
    pub fn read(&self, out: &mut Vec<f32>) -> Result<bool> {
        unsafe {
            if WaitForSingleObject(self.c.event, 200) != WAIT_OBJECT_0 {
                // Détecte un micro débranché, qui ne signale plus jamais l'événement.
                self.c.audio.GetCurrentPadding()?;
                return Ok(false);
            }
            while self.cap.GetNextPacketSize()? > 0 {
                let (mut p, mut n, mut flags) = (std::ptr::null_mut(), 0, 0);
                self.cap.GetBuffer(&mut p, &mut n, &mut flags, None, None)?;
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 {
                    out.resize(out.len() + n as usize, 0.0);
                } else {
                    out.extend_from_slice(std::slice::from_raw_parts(p as *const f32, n as usize));
                }
                self.cap.ReleaseBuffer(n)?;
            }
        }
        Ok(true)
    }
}

/// Sortie vers un périphérique, dans son propre fil.
pub struct Render {
    stop: Arc<AtomicBool>,
    pub failed: Arc<AtomicBool>,
    /// Coupures entendues depuis l'ouverture.
    pub gaps: Arc<AtomicU32>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Render {
    pub fn open(id: String, rx: Consumer<f32>) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let failed = Arc::new(AtomicBool::new(false));
        let gaps = Arc::new(AtomicU32::new(0));
        let (s, f, g) = (stop.clone(), failed.clone(), gaps.clone());
        let thread = std::thread::Builder::new()
            .name("sortie-audio".into())
            .spawn(move || {
                com();
                pro_audio();
                if run(&id, rx, &s, &g).is_err() {
                    f.store(true, Relaxed);
                }
            })
            .ok();
        Self { stop, failed, gaps, thread }
    }
}
impl Drop for Render {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Réserve visée entre les deux horloges : 20 ms.
const TARGET: f32 = 960.0;

/// Lit la file en corrigeant la dérive d'horloge entre micro et sortie.
pub struct Drift {
    rx: Consumer<f32>,
    h: [f32; 4],
    frac: f64,
    fill: f32,
    primed: bool,
}
impl Drift {
    pub fn new(rx: Consumer<f32>) -> Self {
        Self { rx, h: [0.0; 4], frac: 0.0, fill: TARGET, primed: false }
    }
    /// Remplit `out` (mono). Renvoie vrai si la file s'est vidée.
    pub fn pull(&mut self, out: &mut [f32]) -> bool {
        let have = self.rx.slots();
        if !self.primed {
            if (have as f32) < TARGET {
                out.fill(0.0);
                return false;
            }
            self.primed = true;
            self.fill = TARGET;
        }
        // Trop de retard accumulé (PC figé un instant) : on rattrape d'un coup.
        if have > 4800 + out.len() {
            for _ in 0..have - TARGET as usize {
                let _ = self.rx.pop();
            }
            self.fill = TARGET;
        }
        self.fill += 0.02 * (self.rx.slots() as f32 - self.fill);
        let step = 1.0 + ((self.fill - TARGET) as f64 * 4e-6).clamp(-0.004, 0.004);
        for o in out.iter_mut() {
            self.frac += step;
            while self.frac >= 1.0 {
                self.frac -= 1.0;
                let Ok(s) = self.rx.pop() else {
                    self.primed = false;
                    *o = 0.0;
                    return true;
                };
                self.h = [self.h[1], self.h[2], self.h[3], s];
            }
            let [a, b, c, d] = self.h;
            let t = self.frac as f32;
            *o = b + 0.5 * t * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)));
        }
        false
    }
}

fn run(id: &str, rx: Consumer<f32>, stop: &AtomicBool, gaps: &AtomicU32) -> Result<()> {
    let c = open(id, 2, 0, false)?;
    unsafe {
        let size = c.audio.GetBufferSize()?;
        let out: IAudioRenderClient = c.audio.GetService()?;
        let mut drift = Drift::new(rx);
        let mut mono = vec![0f32; size as usize];
        out.GetBuffer(size)?;
        out.ReleaseBuffer(size, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)?;
        c.audio.Start()?;
        while !stop.load(Relaxed) {
            if WaitForSingleObject(c.event, 200) != WAIT_OBJECT_0 {
                c.audio.GetCurrentPadding()?;
                continue;
            }
            let n = size - c.audio.GetCurrentPadding()?;
            if n == 0 {
                continue;
            }
            let m = &mut mono[..n as usize];
            m.fill(0.0);
            if drift.pull(m) {
                gaps.fetch_add(1, Relaxed);
            }
            let p = out.GetBuffer(n)? as *mut f32;
            for (i, s) in m.iter().enumerate() {
                *p.add(2 * i) = *s;
                *p.add(2 * i + 1) = *s;
            }
            out.ReleaseBuffer(n, 0)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices;

    fn device(var: &str, list: Vec<devices::Device>) -> devices::Device {
        let want = std::env::var(var).unwrap();
        list.into_iter().find(|d| d.name.contains(&want)).expect("périphérique absent")
    }
    fn secs() -> f32 {
        std::env::var("DUREE").ok().and_then(|s| s.parse().ok()).unwrap_or(5.0)
    }
    /// Outil d'essai : MICRO=nom WAV=fichier DUREE=s cargo test capter -- --ignored
    #[test]
    #[ignore]
    fn capter() {
        com();
        let d = device("MICRO", devices::all().inputs);
        let c = Capture::open(&d.id, true).unwrap();
        let mut v = vec![];
        while (v.len() as f32) < secs() * 48000.0 {
            c.read(&mut v).unwrap();
        }
        let spec = hound::WavSpec { channels: 1, sample_rate: 48000, bits_per_sample: 32, sample_format: hound::SampleFormat::Float };
        let mut w = hound::WavWriter::create(std::env::var("WAV").unwrap(), spec).unwrap();
        v.iter().for_each(|s| w.write_sample(*s).unwrap());
        w.finalize().unwrap();
        for c in v.chunks(24000) {
            print!("{:.0} ", 20.0 * (c.iter().map(|s| s * s).sum::<f32>() / c.len() as f32).sqrt().max(1e-6).log10());
        }
        println!("dB");
    }
    /// Outil d'essai : SORTIE=nom WAV=fichier cargo test jouer -- --ignored
    #[test]
    #[ignore]
    fn jouer() {
        com();
        let d = device("SORTIE", devices::all().outputs);
        let v: Vec<f32> = hound::WavReader::open(std::env::var("WAV").unwrap()).unwrap().samples::<i16>().map(|s| s.unwrap() as f32 / 32768.0).collect();
        let (mut tx, rx) = rtrb::RingBuffer::new(v.len() + 9600);
        // Trop de réserve ferait sauter le début : on alimente au fil de l'eau.
        let r = Render::open(d.id, rx);
        for c in v.chunks(480) {
            c.iter().for_each(|s| tx.push(*s).unwrap());
            while tx.slots() < v.len() + 9600 - 2400 {
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        }
        assert!(!r.failed.load(Relaxed));
    }
    #[test]
    #[ignore]
    fn lister() {
        com();
        let d = devices::all();
        for (t, l) in [("entrée", &d.inputs), ("sortie", &d.outputs)] {
            for x in l {
                println!("{t} {} défaut={} câble={} | {}", x.name, x.default, x.cable, x.hardware);
            }
        }
        println!("choix : {:?} -> {:?}", d.microphone(None, None).map(|m| m.name), d.cable(None).map(|c| (c.0.name, c.1.map(|m| m.name))));
    }

    #[test]
    fn la_derive_d_horloge_ne_coupe_pas_le_son() {
        // Micro 0,03 % plus rapide puis plus lent que la sortie, pendant 5 minutes.
        for ppm in [300.0, -300.0] {
            let (mut tx, rx) = rtrb::RingBuffer::new(19200);
            let mut d = Drift::new(rx);
            let (mut acc, mut ph, mut gaps, mut jump) = (0f64, 0f32, 0, 0f32);
            let mut last = 0.0;
            for k in 0..30_000 {
                acc += 480.0 * (1.0 + ppm * 1e-6);
                while acc >= 480.0 {
                    acc -= 480.0;
                    for _ in 0..480 {
                        ph = (ph + 0.0288) % std::f32::consts::TAU;
                        tx.push(ph.sin()).expect("file pleine");
                    }
                }
                let mut o = [0f32; 480];
                gaps += d.pull(&mut o) as u32;
                if k > 10 {
                    for s in o {
                        jump = jump.max((s - last).abs());
                        last = s;
                    }
                } else {
                    last = o[479];
                }
            }
            assert_eq!(gaps, 0, "{ppm} ppm");
            assert!(jump < 0.032, "clic de {jump}");
        }
    }
}
