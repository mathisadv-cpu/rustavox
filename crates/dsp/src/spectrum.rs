//! Spectre en bandes logarithmiques pour l'affichage.
use crate::SR;
use realfft::{RealFftPlanner, RealToComplex};
use std::sync::Arc;

const N: usize = 2048;
pub const BANDS: usize = 72;
const LO: f32 = 70.0;
const HI: f32 = 16000.0;

pub struct Spectrum {
    fft: Arc<dyn RealToComplex<f32>>,
    win: Vec<f32>,
    ring: Vec<f32>,
    pos: usize,
}
impl Spectrum {
    pub fn new() -> Self {
        let win = (0..N).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / N as f32).cos()).collect();
        Self { fft: RealFftPlanner::new().plan_fft_forward(N), win, ring: vec![0.0; N], pos: 0 }
    }
    pub fn push(&mut self, x: &[f32]) {
        for &s in x {
            self.ring[self.pos] = s;
            self.pos = (self.pos + 1) % N;
        }
    }
    /// Niveau de chaque bande en dBFS.
    pub fn bands(&self) -> Vec<f32> {
        let mut t: Vec<f32> = (0..N).map(|i| self.ring[(self.pos + i) % N] * self.win[i]).collect();
        let mut f = self.fft.make_output_vec();
        if self.fft.process(&mut t, &mut f).is_err() {
            return vec![-100.0; BANDS];
        }
        let bin = |k: usize| LO * (HI / LO).powf(k as f32 / BANDS as f32) * N as f32 / SR;
        (0..BANDS)
            .map(|k| {
                let (a, b) = (bin(k), bin(k + 1));
                let (i, j) = (a.round() as usize, (b.round() as usize).max(a.round() as usize + 1));
                let m = f[i..j.min(f.len())].iter().map(|c| c.norm_sqr()).fold(0f32, f32::max);
                (10.0 * (m * 16.0 / (N * N) as f32).max(1e-10).log10()).max(-100.0)
            })
            .collect()
    }
}

/// Fréquence centrale de la bande `k`.
pub fn center(k: usize) -> f32 {
    LO * (HI / LO).powf((k as f32 + 0.5) / BANDS as f32)
}
