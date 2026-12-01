//! CPython's `random.Random` (P5.8): the MT19937 generator with CPython's
//! seeding and the draws the bots make, so a bot seeded the same way draws the
//! same numbers in Python, TypeScript (`web/src/lib/server/bots/mt.ts`) and
//! Rust.
//!
//! Bots draw from their own generator. A live table seeds it from the
//! operating system's randomness (D-8); tests and the parity checks pass a
//! fixed seed. This is not a cryptographic generator and never deals.

const N: usize = 624;
const M: usize = 397;
const UPPER: u32 = 0x8000_0000;
const LOWER: u32 = 0x7fff_ffff;
const MATRIX: u32 = 0x9908_b0df;

#[derive(Clone)]
pub struct PythonRandom {
    mt: [u32; N],
    index: usize,
}

impl PythonRandom {
    /// Seeded as `random.Random(seed)` with a whole number.
    pub fn new(seed: u64) -> PythonRandom {
        // CPython splits the seed into 32-bit words, least significant first.
        let key: Vec<u32> = if seed >> 32 == 0 { vec![seed as u32] } else { vec![seed as u32, (seed >> 32) as u32] };
        let mut generator = PythonRandom { mt: [0; N], index: N + 1 };
        generator.init_by_array(&key);
        generator
    }

    fn init_genrand(&mut self, s: u32) {
        self.mt[0] = s;
        for i in 1..N {
            let prev = self.mt[i - 1] ^ (self.mt[i - 1] >> 30);
            self.mt[i] = 1_812_433_253u32.wrapping_mul(prev).wrapping_add(i as u32);
        }
        self.index = N;
    }

    fn init_by_array(&mut self, key: &[u32]) {
        self.init_genrand(19_650_218);
        let (mut i, mut j) = (1usize, 0usize);
        for _ in 0..N.max(key.len()) {
            let prev = self.mt[i - 1] ^ (self.mt[i - 1] >> 30);
            self.mt[i] = (self.mt[i] ^ prev.wrapping_mul(1_664_525)).wrapping_add(key[j]).wrapping_add(j as u32);
            i += 1;
            j += 1;
            if i >= N {
                self.mt[0] = self.mt[N - 1];
                i = 1;
            }
            if j >= key.len() {
                j = 0;
            }
        }
        for _ in 1..N {
            let prev = self.mt[i - 1] ^ (self.mt[i - 1] >> 30);
            self.mt[i] = (self.mt[i] ^ prev.wrapping_mul(1_566_083_941)).wrapping_sub(i as u32);
            i += 1;
            if i >= N {
                self.mt[0] = self.mt[N - 1];
                i = 1;
            }
        }
        self.mt[0] = 0x8000_0000;
        self.index = N;
    }

    fn twist(&mut self) {
        for k in 0..N {
            let y = (self.mt[k] & UPPER) | (self.mt[(k + 1) % N] & LOWER);
            self.mt[k] = self.mt[(k + M) % N] ^ (y >> 1) ^ if y & 1 == 1 { MATRIX } else { 0 };
        }
        self.index = 0;
    }

    /// The next 32-bit output, as CPython's `genrand_uint32`.
    pub fn next_u32(&mut self) -> u32 {
        if self.index >= N {
            self.twist();
        }
        let mut y = self.mt[self.index];
        self.index += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9d2c_5680;
        y ^= (y << 15) & 0xefc6_0000;
        y ^ (y >> 18)
    }

    /// `random.random()`: a float in [0, 1) with 53 random bits.
    pub fn random(&mut self) -> f64 {
        let a = (self.next_u32() >> 5) as f64;
        let b = (self.next_u32() >> 6) as f64;
        (a * 67_108_864.0 + b) / 9_007_199_254_740_992.0
    }

    /// `random.getrandbits(k)` for 1 ≤ k ≤ 32.
    pub fn getrandbits32(&mut self, k: u32) -> u32 {
        assert!((1..=32).contains(&k), "getrandbits32 takes 1 to 32 bits");
        self.next_u32() >> (32 - k)
    }
}

#[cfg(test)]
mod tests {
    use super::PythonRandom;

    // Drawn from CPython 3.12's `random.Random`.
    #[test]
    fn matches_cpython() {
        assert_eq!(PythonRandom::new(0).random(), 0.844_421_851_525_048_1);
        let mut wide = PythonRandom::new(u64::MAX);
        assert_eq!(wide.random(), 0.021_825_695_401_270_107);
        assert_eq!(wide.random(), 0.338_095_326_861_375_8);
        let mut mid = PythonRandom::new(12_345_678_901);
        assert_eq!(mid.getrandbits32(32), 4_063_089_813);
        assert_eq!(mid.random(), 0.596_584_970_712_661_4);
    }
}
