#![forbid(unsafe_code)]
pub const N: usize = 5;
pub type Values = [f64; N];
pub const FORMANT_1: usize = 0;
pub const FORMANT_2: usize = 1;
pub const BRIGHTNESS: usize = 2;
pub const GAIN: usize = 3;
pub const BYPASS: usize = 4;
pub const MAX_STATE: usize = 8 + 256 * 12;
pub const STATE_SIZE: usize = 8 + 12 * N;

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct LFParameter {
    pub id: u32,
    pub unit: u32,
    pub minimum: f64,
    pub maximum: f64,
    pub initial: f64,
}
const fn param(id: u32, unit: u32, minimum: f64, maximum: f64) -> LFParameter {
    LFParameter {
        id,
        unit,
        minimum,
        maximum,
        initial: 0.0,
    }
}
pub const REGISTRY: [LFParameter; N] = [
    param(100, 1, -3., 3.),
    param(101, 1, -3., 3.),
    param(102, 2, -6., 6.),
    param(103, 2, -24., 6.),
    param(104, 0, 0., 1.),
];
pub const LABELS: [&str; N] = [
    "Formant 1",
    "Formant 2",
    "Brightness",
    "Output gain",
    "Bypass",
];
pub fn index(id: u32) -> Option<usize> {
    REGISTRY.iter().position(|p| p.id == id)
}
impl LFParameter {
    pub fn valid(self, v: f64) -> bool {
        (self.minimum..=self.maximum).contains(&v) && (self.unit != 0 || v == 0. || v == 1.)
    }
    pub fn clamp(self, v: f64) -> f64 {
        if self.unit == 0 {
            (v >= 0.5) as u8 as f64
        } else {
            v.clamp(self.minimum, self.maximum)
        }
    }
    pub fn physical(self, u: f64) -> f64 {
        self.clamp(self.minimum + u * (self.maximum - self.minimum))
    }
    pub fn normalized(self, v: f64) -> f64 {
        (self.clamp(v) - self.minimum) / (self.maximum - self.minimum)
    }
}

pub fn encode(values: Values) -> [u8; STATE_SIZE] {
    let mut data = [0; STATE_SIZE];
    data[..4].copy_from_slice(b"LFST");
    data[4..8].copy_from_slice(&(N as u32).to_le_bytes());
    for ((p, v), rec) in REGISTRY
        .iter()
        .zip(values)
        .zip(data[8..].chunks_exact_mut(12))
    {
        rec[..4].copy_from_slice(&p.id.to_le_bytes());
        rec[4..].copy_from_slice(&v.to_le_bytes());
    }
    data
}
pub fn payload_len(header: &[u8]) -> Option<usize> {
    if header.get(..4)? != b"LFST" {
        return None;
    }
    let n = u32::from_le_bytes(header.get(4..8)?.try_into().ok()?) as usize;
    if n > 256 {
        return None;
    }
    Some(8 + 12 * n)
}
pub fn decode(data: &[u8]) -> Option<Values> {
    if payload_len(data)? != data.len() {
        return None;
    }
    let mut values = REGISTRY.map(|p| p.initial);
    let mut seen = [0u32; 256];
    for (i, r) in data[8..].chunks_exact(12).enumerate() {
        let id = u32::from_le_bytes(r[..4].try_into().ok()?);
        let v = f64::from_le_bytes(r[4..].try_into().ok()?);
        if !v.is_finite() || seen[..i].contains(&id) {
            return None;
        }
        seen[i] = id;
        if let Some(j) = index(id) {
            if !REGISTRY[j].valid(v) {
                return None;
            }
            values[j] = v
        }
    }
    Some(values)
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Ramp {
    pub value: f64,
    target: f64,
    step: f64,
    remaining: u32,
}
impl Ramp {
    pub fn set(&mut self, v: f64) {
        *self = Self {
            value: v,
            target: v,
            ..Self::default()
        }
    }
    pub fn to(&mut self, v: f64, n: u32) {
        if v == self.target {
            return;
        }
        if n == 0 {
            self.set(v);
            return;
        }
        self.target = v;
        self.remaining = n;
        self.step = (v - self.value) / f64::from(n);
    }
    pub fn next(&mut self) -> f64 {
        if self.remaining > 0 {
            self.remaining -= 1;
            if self.remaining == 0 {
                self.value = self.target
            } else {
                self.value += self.step
            }
        }
        self.value
    }
}
