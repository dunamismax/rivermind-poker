pub mod akq;
pub mod kuhn;

#[cfg(test)]
mod fingerprint_tests {
    use std::time::Instant;

    use super::akq::Akq;
    use super::kuhn::Kuhn;
    use crate::cfr::{DcfrParams, Solver};
    use crate::game::{Game, NodeInfo};

    fn strategy_fingerprint<G: Game>(s: &Solver<G>) -> u64 {
        let g = s.game();
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        for n in 0..g.num_nodes() as u32 {
            if matches!(g.node(n), NodeInfo::Decision { .. }) {
                for v in s.average_strategy(n) {
                    h ^= v.to_bits() as u64;
                    h = h.wrapping_mul(0x0000_0100_0000_01b3);
                }
            }
        }
        h
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct Pin {
        fp: u64,
        ev0: u32,
        ev1: u32,
        expl: u32,
    }

    fn check<G: Game>(name: &str, s: &Solver<G>, want: Pin, wall: std::time::Duration) {
        let e = s.exploitability();
        let (ev0, ev1) = (s.expected_value(0), s.expected_value(1));
        let got = Pin { fp: strategy_fingerprint(s), ev0: ev0.to_bits(), ev1: ev1.to_bits(), expl: e.chips.to_bits() };

        println!(
            "{name}: fp {:#018x}  EV0 {ev0:.9} ({:#010x})  EV1 {ev1:.9} ({:#010x})  expl {:.9} ({:#010x})  {wall:.3?}",
            got.fp, got.ev0, got.ev1, e.chips, got.expl,
        );

        assert_eq!(got.fp, want.fp, "{name}: average strategies moved");
        assert_eq!(got.ev0, want.ev0, "{name}: EV(0) moved: {ev0:.9} vs {:.9}", f32::from_bits(want.ev0));
        assert_eq!(got.ev1, want.ev1, "{name}: EV(1) moved: {ev1:.9} vs {:.9}", f32::from_bits(want.ev1));
        assert_eq!(
            got.expl,
            want.expl,
            "{name}: exploitability moved: {:.9} vs {:.9}",
            e.chips,
            f32::from_bits(want.expl)
        );
    }

    const KUHN_ITERS: u64 = 10_000;
    const AKQ_ITERS: u64 = 1_000;

    // Pinned bit-exact constants harvested on main at 4899313 (identical with and
    // without `--features parallel`). Kept verbatim when `games` became `pub(crate)`.
    const KUHN: Pin = Pin { fp: 0xc78f2294800dddc1, ev0: 0xbd638e2b, ev1: 0x3d638e35, expl: 0x38272800 };
    const AKQ_P1_B1: Pin = Pin { fp: 0xe666997eb4d8bae2, ev0: 0x00000000, ev1: 0x00000000, expl: 0x00000000 };
    const AKQ_P1_BHALF: Pin = Pin { fp: 0x9d0d05376377328f, ev0: 0xbce38e35, ev1: 0x3ce38e30, expl: 0x389a0000 };
    const AKQ_P1_BQUARTER: Pin = Pin { fp: 0x41d5c88652b86a66, ev0: 0xbccccccb, ev1: 0x3cccccd5, expl: 0x37fe0000 };

    #[test]
    fn fingerprint_1_kuhn() {
        let mut s = Solver::new(Kuhn::new());
        let t0 = Instant::now();
        s.run(KUHN_ITERS, &DcfrParams::default(), 0, |_, _, _| {});
        check("kuhn", &s, KUHN, t0.elapsed());
    }

    #[test]
    fn fingerprint_2_akq_all_three_variants() {
        for (pot, bet, want, tag) in [
            (1.0, 1.0, AKQ_P1_B1, "akq P1 B1"),
            (1.0, 0.5, AKQ_P1_BHALF, "akq P1 B0.5"),
            (1.0, 0.25, AKQ_P1_BQUARTER, "akq P1 B0.25"),
        ] {
            let mut s = Solver::new(Akq::new(pot, bet));
            let t0 = Instant::now();
            s.run(AKQ_ITERS, &DcfrParams::default(), 0, |_, _, _| {});
            check(tag, &s, want, t0.elapsed());
        }
    }
}
