//! SplitMix64 (seeding) and xoshiro256++ (streams).

pub struct SplitMix64(pub u64);

impl SplitMix64 {
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

/// One SplitMix64 step from state `x`: the output for state `x`.
fn splitmix_step(x: u64) -> u64 {
    SplitMix64(x).next_u64()
}

#[derive(Clone, Debug)]
pub struct Xoshiro {
    pub s: [u64; 4],
}

impl Xoshiro {
    #[cfg(test)]
    pub fn from_state(s: [u64; 4]) -> Self {
        Xoshiro { s }
    }

    /// The stream of random call site `site` in replication `rep`.
    pub fn for_site(seed: u64, rep: u32, site: u32) -> Self {
        let mut h = splitmix_step(seed);
        h = splitmix_step(h ^ rep as u64);
        h = splitmix_step(h ^ site as u64);
        let mut sm = SplitMix64(h);
        let s = [sm.next_u64(), sm.next_u64(), sm.next_u64(), sm.next_u64()];
        Xoshiro { s }
    }

    #[inline]
    pub fn next_u64(&mut self) -> u64 {
        let s = &mut self.s;
        let result = s[0].wrapping_add(s[3]).rotate_left(23).wrapping_add(s[0]);
        let t = s[1] << 17;
        s[2] ^= s[0];
        s[3] ^= s[1];
        s[1] ^= s[2];
        s[0] ^= s[3];
        s[2] ^= t;
        s[3] = s[3].rotate_left(45);
        result
    }

    /// Uniform in [0, 1) from the top 53 bits.
    #[inline]
    pub fn uniform(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 * (1.0 / 9007199254740992.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splitmix_reference() {
        let mut sm = SplitMix64(1234567);
        let want = [
            6457827717110365317u64,
            3203168211198807973,
            9817491932198370423,
            4593380528125082431,
            16408922859458223821,
        ];
        for w in want {
            assert_eq!(sm.next_u64(), w);
        }
    }

    #[test]
    fn xoshiro_first_output() {
        let mut x = Xoshiro::from_state([1, 2, 3, 4]);
        assert_eq!(x.next_u64(), 41943041);
        // second output by hand from the updated state:
        // after step 1: s = [7, 0, 262146, 211106232532992 (3^1... computed below)]
        let mut s = [1u64, 2, 3, 4];
        let t = s[1] << 17;
        s[2] ^= s[0];
        s[3] ^= s[1];
        s[1] ^= s[2];
        s[0] ^= s[3];
        s[2] ^= t;
        s[3] = s[3].rotate_left(45);
        assert_eq!(s, x.s);
        let r2 = (s[0].wrapping_add(s[3])).rotate_left(23).wrapping_add(s[0]);
        assert_eq!(x.next_u64(), r2);
    }

    #[test]
    fn uniform_range_and_streams_differ() {
        let mut a = Xoshiro::for_site(1, 0, 0);
        let mut b = Xoshiro::for_site(1, 0, 1);
        let mut c = Xoshiro::for_site(1, 1, 0);
        let (x, y, z) = (a.next_u64(), b.next_u64(), c.next_u64());
        assert!(x != y && x != z && y != z);
        for _ in 0..1000 {
            let u = a.uniform();
            assert!((0.0..1.0).contains(&u));
        }
    }

    #[test]
    fn distinct_streams_and_no_xor_collision() {
        let mut seen = std::collections::HashSet::new();
        for seed in 0..=9u64 {
            for rep in 0..2000u32 {
                for site in 0..100u32 {
                    let first = Xoshiro::for_site(seed, rep, site).next_u64();
                    assert!(seen.insert(first), "collision at {seed} {rep} {site}");
                }
            }
        }
        assert_eq!(seen.len(), 2_000_000);
        // These two used to share every stream under the XOR mix.
        for site in 0..100 {
            let a = Xoshiro::for_site(1, 0, site).next_u64();
            let b = Xoshiro::for_site(11698534113733411902, 1, site).next_u64();
            assert_ne!(a, b);
        }
    }
}
