//! NumPy's default generator (P9.3b): `np.random.default_rng(entropy)`, a
//! PCG64 seeded through a `SeedSequence`, with the two draws the trainer makes
//! from it, `random()` and `integers(1 << 62)`, and the draws AIVAT's sampled
//! boards make, `choice(pool, k, replace=False)` (P9.3c).
//!
//! The Python trainer (`rivermind/bots/blueprint/mccfr.py`) seeds one from
//! `[seed, chunk index]` for each chunk, and deals, picks depth classes and
//! seeds its action sampler (`pyrandom`) from it. The Rust trainer draws the
//! same numbers in the same order, so a chunk computes the same changes in
//! either language. The constants and steps are NumPy's
//! (`numpy/random/bit_generator.pyx`, `numpy/random/src/pcg64`); the tests hold
//! them to values NumPy printed.

const INIT_A: u32 = 0x43b0_d7e5;
const MULT_A: u32 = 0x931e_8875;
const INIT_B: u32 = 0x8b51_f9dd;
const MULT_B: u32 = 0x58f3_8ded;
const MIX_MULT_L: u32 = 0xca01_f9dd;
const MIX_MULT_R: u32 = 0x4973_f715;
const XSHIFT: u32 = 16;
const POOL: usize = 4;

/// `SeedSequence(entropy)` with no spawn key: its pool of four words.
pub struct SeedSequence {
    pool: [u32; POOL],
}

fn hashmix(value: u32, hash_const: &mut u32) -> u32 {
    let mut value = value ^ *hash_const;
    *hash_const = hash_const.wrapping_mul(MULT_A);
    value = value.wrapping_mul(*hash_const);
    value ^ (value >> XSHIFT)
}

fn mix(x: u32, y: u32) -> u32 {
    let result = MIX_MULT_L.wrapping_mul(x).wrapping_sub(MIX_MULT_R.wrapping_mul(y));
    result ^ (result >> XSHIFT)
}

impl SeedSequence {
    /// From whole numbers, each split into 32-bit words, least significant first, as NumPy coerces a list of ints.
    pub fn new(entropy: &[u64]) -> SeedSequence {
        let mut words = Vec::new();
        for &n in entropy {
            if n == 0 {
                words.push(0);
            }
            let mut n = n;
            while n > 0 {
                words.push(n as u32);
                n >>= 32;
            }
        }
        let mut pool = [0u32; POOL];
        let mut hash_const = INIT_A;
        for (i, slot) in pool.iter_mut().enumerate() {
            *slot = hashmix(words.get(i).copied().unwrap_or(0), &mut hash_const);
        }
        for i_src in 0..POOL {
            for i_dst in 0..POOL {
                if i_src != i_dst {
                    let h = hashmix(pool[i_src], &mut hash_const);
                    pool[i_dst] = mix(pool[i_dst], h);
                }
            }
        }
        for &word in words.iter().skip(POOL) {
            for slot in pool.iter_mut() {
                let h = hashmix(word, &mut hash_const);
                *slot = mix(*slot, h);
            }
        }
        SeedSequence { pool }
    }

    pub fn pool(&self) -> [u32; POOL] {
        self.pool
    }

    /// `generate_state(n, np.uint64)`: pairs of 32-bit words, the first the low half.
    pub fn generate_state_u64(&self, n: usize) -> Vec<u64> {
        let mut hash_const = INIT_B;
        let mut words = Vec::with_capacity(2 * n);
        for i in 0..2 * n {
            let mut v = self.pool[i % POOL] ^ hash_const;
            hash_const = hash_const.wrapping_mul(MULT_B);
            v = v.wrapping_mul(hash_const);
            v ^= v >> XSHIFT;
            words.push(v);
        }
        words.chunks(2).map(|p| p[0] as u64 | (p[1] as u64) << 32).collect()
    }
}

const PCG_MULT: u128 = (2_549_297_995_355_413_924u128 << 64) | 4_865_540_595_714_422_341u128;

/// NumPy's `PCG64` (XSL-RR 128/64).
#[derive(Clone)]
pub struct Pcg64 {
    state: u128,
    inc: u128,
    /// The upper half of a 64-bit draw kept for the next 32-bit one, as NumPy's `pcg64_next32` keeps it.
    spare: Option<u32>,
}

impl Pcg64 {
    /// `np.random.default_rng(entropy)`'s bit generator.
    pub fn default_rng(entropy: &[u64]) -> Pcg64 {
        let words = SeedSequence::new(entropy).generate_state_u64(4);
        let seed = (words[0] as u128) << 64 | words[1] as u128;
        let initseq = (words[2] as u128) << 64 | words[3] as u128;
        let mut rng = Pcg64 { state: 0, inc: (initseq << 1) | 1, spare: None };
        rng.step();
        rng.state = rng.state.wrapping_add(seed);
        rng.step();
        rng
    }

    fn step(&mut self) {
        self.state = self.state.wrapping_mul(PCG_MULT).wrapping_add(self.inc);
    }

    pub fn next_u64(&mut self) -> u64 {
        self.step();
        let s = self.state;
        ((s >> 64) as u64 ^ s as u64).rotate_right((s >> 122) as u32)
    }

    /// `Generator.random()`: 53 random bits in [0, 1).
    pub fn random(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 * (1.0 / 9_007_199_254_740_992.0)
    }

    /// `Generator.integers(1 << 62)`. NumPy's bounded draw (Lemire's method)
    /// over a power of two takes the high bits of one draw and never rejects.
    pub fn integers_62(&mut self) -> u64 {
        self.next_u64() >> 2
    }

    /// `pcg64_next32`: the low half of a 64-bit draw, keeping the high half for the next call.
    pub fn next_u32(&mut self) -> u32 {
        if let Some(spare) = self.spare.take() {
            return spare;
        }
        let next = self.next_u64();
        self.spare = Some((next >> 32) as u32);
        next as u32
    }

    /// `random_bounded_uint64(0, rng)`, a whole number from 0 to `rng`
    /// inclusive, for `rng` below 2³²: Lemire's method on 32-bit draws, as
    /// NumPy's `buffered_bounded_lemire_uint32` makes it.
    pub fn bounded(&mut self, rng: u32) -> u32 {
        if rng == 0 {
            return 0;
        }
        if rng == u32::MAX {
            return self.next_u32();
        }
        let excl = rng + 1;
        let mut m = self.next_u32() as u64 * excl as u64;
        let mut leftover = m as u32;
        if leftover < excl {
            let threshold = (u32::MAX - rng) % excl;
            while leftover < threshold {
                m = self.next_u32() as u64 * excl as u64;
                leftover = m as u32;
            }
        }
        (m >> 32) as u32
    }

    /// `Generator.choice(n, k, replace=False)`, every draw NumPy's. A
    /// population above 10,000 of which more than a fiftieth is drawn is
    /// shuffled from its tail (`_shuffle_int`) and its last `k` taken; any
    /// other draw is Floyd's algorithm, the chosen indices then shuffled.
    pub fn choice_without_replacement(&mut self, n: usize, k: usize) -> Vec<usize> {
        assert!(k <= n && n <= u32::MAX as usize, "choice draws k of n");
        if n > 10_000 && k > n / 50 {
            let mut idx: Vec<usize> = (0..n).collect();
            for i in (n.saturating_sub(k).max(1)..n).rev() {
                let j = self.bounded(i as u32) as usize;
                idx.swap(i, j);
            }
            return idx.split_off(n - k);
        }
        let mut chosen: Vec<usize> = Vec::with_capacity(k);
        let mut seen = std::collections::HashSet::with_capacity(k);
        for j in n - k..n {
            let val = self.bounded(j as u32) as usize;
            let val = if seen.insert(val) { val } else { j };
            if val == j {
                seen.insert(j);
            }
            chosen.push(val);
        }
        for i in (1..k).rev() {
            let j = self.bounded(i as u32) as usize;
            chosen.swap(i, j);
        }
        chosen
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Values printed by NumPy 2.5.5.
    #[test]
    fn seed_sequence_matches_numpy() {
        assert_eq!(SeedSequence::new(&[0, 0]).pool(), [4_265_667_335, 1_328_953_910, 1_320_288_413, 3_365_567_143]);
        assert_eq!(
            SeedSequence::new(&[7, 123_456]).generate_state_u64(4),
            [8_401_554_909_693_080_706, 201_293_522_829_676_871, 8_175_345_186_857_984_589, 16_573_983_770_463_805_243]
        );
    }

    #[test]
    fn pcg64_matches_numpy() {
        let rng = Pcg64::default_rng(&[0, 0]);
        assert_eq!(rng.state, 35_399_562_948_360_463_058_890_781_895_381_311_971);
        assert_eq!(rng.inc, 87_136_372_517_582_989_555_478_159_403_783_844_777);
        let mut raw = rng.clone();
        assert_eq!(
            [raw.next_u64(), raw.next_u64(), raw.next_u64()],
            [11_749_869_230_777_074_271, 4_976_686_463_289_251_617, 755_828_109_848_996_024]
        );
        let mut r = rng;
        assert_eq!([r.random(), r.random()], [0.6369616873214543, 0.2697867137638703]);
        assert_eq!(r.integers_62(), 188_957_027_462_249_006);
    }

    // `[rng.choice(np.arange(50), 5, replace=False) for _ in range(3)]` with
    // `default_rng(12345)`, and two draws from 50 cards then `random()` with
    // `default_rng(2**63 + 977)`, from NumPy 2.5.5.
    #[test]
    fn choice_matches_numpy() {
        let mut r = Pcg64::default_rng(&[12_345]);
        let draws: Vec<Vec<usize>> = (0..3).map(|_| r.choice_without_replacement(50, 5)).collect();
        assert_eq!(draws, [[32, 10, 49, 37, 15], [15, 29, 27, 17, 39], [44, 28, 12, 33, 45]]);
        let pool: Vec<usize> = (0..52).filter(|c| *c != 7 && *c != 30).collect();
        let mut r = Pcg64::default_rng(&[(1 << 63) + 977]);
        let cards: Vec<Vec<usize>> =
            (0..2).map(|_| r.choice_without_replacement(50, 5).into_iter().map(|i| pool[i]).collect()).collect();
        assert_eq!(cards, [[10, 34, 47, 38, 19], [37, 2, 18, 45, 22]]);
        assert_eq!(r.random(), 0.13977004469352117);
    }
}
