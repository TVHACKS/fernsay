//! What moves the pill: springs, the voice level and its recent past. Ported from btahir/saylark (MIT, see THIRD_PARTY.md).

/// A damped spring, solved exactly, so any frame length gives the same motion. Changing the target keeps the speed.
#[derive(Clone, Copy)]
pub struct Spring {
    pub at: f64,
    pub speed: f64,
    pub to: f64,
    /// Seconds per swing, and damping, where 1 does not overshoot.
    pub feel: (f64, f64),
}

impl Spring {
    pub fn new(at: f64, feel: (f64, f64)) -> Spring {
        Spring { at, speed: 0.0, to: at, feel }
    }

    pub fn snap(&mut self, at: f64) {
        (self.at, self.speed, self.to) = (at, 0.0, at);
    }

    pub fn still(&self) -> bool {
        (self.at - self.to).abs() < 1e-3 && self.speed.abs() < 1e-2
    }

    pub fn step(&mut self, dt: f64) {
        if self.still() {
            return self.snap(self.to);
        }
        let (w, z) = (std::f64::consts::TAU / self.feel.0, self.feel.1);
        let (x, v) = (self.at - self.to, self.speed);
        let (x, v) = if z < 1.0 {
            let d = w * (1.0 - z * z).sqrt();
            let (e, c, s) = ((-z * w * dt).exp(), (d * dt).cos(), (d * dt).sin());
            (e * (x * c + (v + z * w * x) / d * s), e * (v * c - (z * w * v + w * w * x) / d * s))
        } else {
            let (e, k) = ((-w * dt).exp(), v + w * x);
            ((x + k * dt) * e, (v - w * k * dt) * e)
        };
        (self.at, self.speed) = (self.to + x, v);
    }
}

/// The voice level from 0 to 1: quick to rise, slower to fall. -54 dB counts as silence and -22 dB as full.
pub fn follow(level: f64, rms: f64, dt: f64) -> f64 {
    let to = ((20.0 * rms.max(1e-7).log10() + 54.0) / 32.0).clamp(0.0, 1.0);
    level + (to - level) * (1.0 - (-dt / if to > level { 0.018 } else { 0.07 }).exp())
}

const RATE: f64 = 120.0;

/// The level over the last 2.5 seconds.
pub struct Past {
    all: [f64; 300],
    head: usize,
    owed: f64,
    /// Seconds of voice so far. It stands still when nothing is pushed.
    pub clock: f64,
}

impl Past {
    pub fn new() -> Past {
        Past { all: [0.0; 300], head: 0, owed: 0.0, clock: 0.0 }
    }

    pub fn push(&mut self, level: f64, dt: f64) {
        self.owed += dt * RATE;
        let (n, from) = (self.owed as usize, self.all[self.head]);
        self.owed -= n as f64;
        for i in 1..=n {
            self.head = (self.head + 1) % self.all.len();
            self.all[self.head] = from + (level - from) * i as f64 / n as f64;
        }
        self.clock += n as f64 / RATE;
    }

    /// The level this many seconds ago.
    pub fn ago(&self, age: f64) -> f64 {
        let x = age.max(0.0) * RATE;
        let i = x as usize;
        let n = self.all.len();
        if i + 1 >= n {
            return 0.0;
        }
        let (a, b) = (self.all[(self.head + n - i) % n], self.all[(self.head + n - i - 1) % n]);
        a + (b - a) * (x - i as f64)
    }
}

/// 0 below `a`, 1 above `b`, and a soft curve between them.
pub fn ease(a: f64, b: f64, x: f64) -> f64 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn springs_arrive_at_any_frame_rate() {
        for feel in [(0.24, 0.74), (0.13, 1.0), (0.1, 0.22)] {
            let mut ends = [0.0; 2];
            for (end, frames) in ends.iter_mut().zip([6, 24]) {
                let mut s = Spring::new(0.0, feel);
                s.to = 1.0;
                (0..frames).for_each(|_| s.step(0.1 / frames as f64));
                *end = s.at;
                (0..100).for_each(|_| s.step(0.05));
                assert!(s.still() && s.at == 1.0);
            }
            assert!((ends[0] - ends[1]).abs() < 1e-9);
        }
    }

    #[test]
    fn past_is_read_by_age() {
        let mut p = Past::new();
        (0..60).for_each(|_| p.push(1.0, 1.0 / 60.0));
        (0..30).for_each(|_| p.push(0.0, 1.0 / 60.0));
        assert_eq!((p.ago(0.0), p.ago(0.7), p.ago(9.0)), (0.0, 1.0, 0.0));
        assert!((p.clock - 1.5).abs() < 0.02);
        assert_eq!((follow(0.0, 0.0, 1.0), follow(1.0, 1.0, 1.0)), (0.0, 1.0));
    }
}
