//! Linear ADSR envelope.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Adsr {
    /// Seconds.
    pub attack: f32,
    /// Seconds.
    pub decay: f32,
    /// Level 0..=1.
    pub sustain: f32,
    /// Seconds.
    pub release: f32,
}

impl Default for Adsr {
    fn default() -> Self {
        Adsr { attack: 0.001, decay: 0.0, sustain: 1.0, release: 0.03 }
    }
}

impl Adsr {
    pub fn sanitized(self) -> Adsr {
        let f = |v: f32, max: f32| if v.is_finite() { v.clamp(0.0, max) } else { 0.0 };
        Adsr {
            attack: f(self.attack, 10.0),
            decay: f(self.decay, 10.0),
            sustain: if self.sustain.is_finite() { self.sustain.clamp(0.0, 1.0) } else { 1.0 },
            release: f(self.release, 10.0),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stage {
    #[default]
    Idle,
    Attack,
    Decay,
    Sustain,
    Release,
}

/// Runtime state; plain data, no allocation.
#[derive(Clone, Copy, Debug, Default)]
pub struct EnvState {
    pub stage: Stage,
    pub level: f32,
    attack_inc: f32,
    decay_dec: f32,
    sustain: f32,
    release_secs: f32,
    release_dec: f32,
    sr: f32,
}

impl EnvState {
    pub fn start(&mut self, adsr: &Adsr, sr: f32) {
        let a = adsr.sanitized();
        self.sr = sr;
        self.level = 0.0;
        self.attack_inc = 1.0 / (a.attack * sr).max(1.0);
        self.decay_dec = (1.0 - a.sustain) / (a.decay * sr).max(1.0);
        self.sustain = a.sustain;
        self.release_secs = a.release;
        self.stage = Stage::Attack;
    }

    pub fn release(&mut self) {
        if matches!(self.stage, Stage::Attack | Stage::Decay | Stage::Sustain) {
            self.stage = Stage::Release;
            self.release_dec = self.level / (self.release_secs * self.sr).max(1.0);
        }
    }

    pub fn is_done(&self) -> bool {
        self.stage == Stage::Idle
    }

    #[inline]
    pub fn next(&mut self) -> f32 {
        match self.stage {
            Stage::Idle => self.level = 0.0,
            Stage::Attack => {
                self.level += self.attack_inc;
                if self.level >= 1.0 {
                    self.level = 1.0;
                    self.stage = Stage::Decay;
                }
            }
            Stage::Decay => {
                self.level -= self.decay_dec;
                if self.level <= self.sustain {
                    self.level = self.sustain;
                    self.stage = if self.sustain <= 0.0 { Stage::Idle } else { Stage::Sustain };
                }
            }
            Stage::Sustain => self.level = self.sustain,
            Stage::Release => {
                self.level -= self.release_dec;
                if self.level <= 0.0 {
                    self.level = 0.0;
                    self.stage = Stage::Idle;
                }
            }
        }
        self.level
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shape() {
        let adsr = Adsr { attack: 0.01, decay: 0.01, sustain: 0.5, release: 0.01 };
        let mut e = EnvState::default();
        e.start(&adsr, 1000.0);
        let mut v = 0.0;
        for _ in 0..10 {
            v = e.next();
        }
        assert!((v - 1.0).abs() < 1e-5, "peak after attack: {v}");
        for _ in 0..10 {
            v = e.next();
        }
        assert!((v - 0.5).abs() < 1e-5);
        assert_eq!(e.stage, Stage::Sustain);
        e.release();
        for _ in 0..10 {
            e.next();
        }
        assert!(e.is_done());
    }

    #[test]
    fn zero_sustain_finishes() {
        let adsr = Adsr { attack: 0.0, decay: 0.01, sustain: 0.0, release: 1.0 };
        let mut e = EnvState::default();
        e.start(&adsr, 1000.0);
        for _ in 0..20 {
            e.next();
        }
        assert!(e.is_done());
    }

    #[test]
    fn nan_params_are_safe() {
        let adsr = Adsr { attack: f32::NAN, decay: -1.0, sustain: f32::INFINITY, release: f32::NAN };
        let mut e = EnvState::default();
        e.start(&adsr, 44100.0);
        assert!(e.next().is_finite());
    }
}
