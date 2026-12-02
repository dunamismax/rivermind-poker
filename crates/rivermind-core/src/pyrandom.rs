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

    /// Seeded as `random.Random(text)` with a string (CPython's version 2
    /// seeding): the whole number whose big-endian bytes are the text's UTF-8
    /// followed by their SHA-512, split into 32-bit words as a whole number is.
    pub fn from_text(text: &str) -> PythonRandom {
        use sha2::{Digest, Sha512};
        let mut bytes = text.as_bytes().to_vec();
        bytes.extend_from_slice(&Sha512::digest(text.as_bytes()));
        // Least significant word first, high zero words dropped.
        let mut key: Vec<u32> =
            bytes.rchunks(4).map(|chunk| chunk.iter().fold(0u32, |word, &b| (word << 8) | u32::from(b))).collect();
        while key.len() > 1 && *key.last().unwrap() == 0 {
            key.pop();
        }
        let mut generator = PythonRandom { mt: [0; N], index: N + 1 };
        generator.init_by_array(&key);
        generator
    }

    /// The generator's whole state: the 624 words, then the position in them,
    /// as `mt.ts`'s `getState` writes it. A bot served from the Node addon
    /// (`serve.rs`) draws from the table's generator by taking its state and
    /// handing it back, so it draws exactly as a bot in TypeScript would.
    pub fn state(&self) -> Vec<u32> {
        let mut out = self.mt.to_vec();
        out.push(self.index as u32);
        out
    }

    /// A generator in the state `state` wrote.
    pub fn from_state(state: &[u32]) -> Result<PythonRandom, String> {
        if state.len() != N + 1 {
            return Err(format!("a generator's state is {} words, not {}", N + 1, state.len()));
        }
        let index = state[N] as usize;
        if index > N + 1 {
            return Err(format!("a generator's position is at most {}, not {index}", N + 1));
        }
        let mut mt = [0u32; N];
        mt.copy_from_slice(&state[..N]);
        Ok(PythonRandom { mt, index })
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

    /// `random.getrandbits(k)` for 1 ≤ k ≤ 64: words fill from the least
    /// significant end, and the last keeps its top bits.
    pub fn getrandbits(&mut self, k: u32) -> u64 {
        assert!((1..=64).contains(&k), "getrandbits takes 1 to 64 bits");
        if k <= 32 {
            return self.getrandbits32(k) as u64;
        }
        let low = self.next_u32() as u64;
        let high = (self.next_u32() >> (64 - k)) as u64;
        (high << 32) | low
    }

    /// `_randbelow(n)`: a uniform whole number below `n`, by rejection on
    /// `n.bit_length()` bits.
    pub fn below(&mut self, n: u64) -> u64 {
        assert!(n > 0, "below takes a positive bound");
        let k = 64 - n.leading_zeros();
        loop {
            let r = self.getrandbits(k);
            if r < n {
                return r;
            }
        }
    }

    /// `randint(a, b)`: a uniform whole number from `a` to `b` inclusive.
    pub fn randint(&mut self, a: i64, b: i64) -> i64 {
        assert!(b >= a, "empty range for randint");
        a + self.below((b - a + 1) as u64) as i64
    }

    /// `randrange(n)`.
    pub fn randrange(&mut self, n: usize) -> usize {
        self.below(n as u64) as usize
    }

    /// `choice(items)`.
    pub fn choice<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len() as u64) as usize]
    }

    /// `shuffle(items)`, in place.
    pub fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            let j = self.below(i as u64 + 1) as usize;
            items.swap(i, j);
        }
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

    // `random.Random(text)` in CPython 3.12.
    #[test]
    fn string_seeds_match_cpython() {
        let mut r = PythonRandom::from_text("differential:0:2");
        assert_eq!(r.random(), 0.119_442_658_283_609);
        assert_eq!(r.getrandbits32(32), 4_162_123_056);
        assert_eq!(PythonRandom::from_text("0:9").random(), 0.363_167_115_750_219_54);
        assert_eq!(PythonRandom::from_text("").random(), 0.960_225_652_564_187_5);
    }

    // `r = random.Random(7); [r.randint(1, 100), r.randrange(9), r.choice("abcdefghij"),
    // r.getrandbits(64)]` and `r.shuffle(x := list(range(10)))`, in CPython 3.12.
    #[test]
    fn draws_as_cpython() {
        let mut r = PythonRandom::new(7);
        assert_eq!(r.randint(1, 100), 42);
        assert_eq!(r.randrange(9), 2);
        assert_eq!(*r.choice(&['a', 'b', 'c', 'd', 'e', 'f', 'g', 'h', 'i', 'j']), 'g');
        assert_eq!(r.getrandbits(64), 890_727_360_438_182_992);
        let mut x: Vec<u32> = (0..10).collect();
        r.shuffle(&mut x);
        assert_eq!(x, vec![3, 6, 5, 7, 0, 4, 2, 9, 8, 1]);
    }

    #[test]
    fn a_state_hands_the_generator_on_where_it_was() {
        let fresh = PythonRandom::new(3);
        assert_eq!(fresh.state().len(), 625);
        assert_eq!(fresh.state()[624], 624);
        let mut a = PythonRandom::new(11);
        for _ in 0..700 {
            a.random();
        }
        let mut b = PythonRandom::from_state(&a.state()).unwrap();
        for _ in 0..1_000 {
            assert_eq!(a.next_u32(), b.next_u32());
        }
        assert!(PythonRandom::from_state(&[0; 624]).is_err());
        let mut bad = a.state();
        bad[624] = 626;
        assert!(PythonRandom::from_state(&bad).is_err());
    }
}
