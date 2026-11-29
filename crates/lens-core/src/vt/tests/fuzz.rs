//! See the provenance note in `tests/mod.rs`.

use super::*;

// ---- fuzz-style ----

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        // The constants of Knuth's MMIX LCG; any fixed generator would do.
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

const TOKENS: &[&[u8]] = &[
    b"\x1b[",
    b"\x1b]",
    b"\x1bP",
    b"\x1b_",
    b"\x1b(",
    b"\x1b\\",
    b"\x07",
    b"\x18",
    b"\x1a",
    b"\x1b",
    b";",
    b":",
    b"?",
    b"!",
    b" ",
    b"0",
    b"1",
    b"9",
    b"38;5;",
    b"38;2;",
    b"4:3",
    b"m",
    b"H",
    b"J",
    b"K",
    b"r",
    b"h",
    b"l",
    b"A",
    b"B",
    b"C",
    b"D",
    b"L",
    b"M",
    b"P",
    b"X",
    b"@",
    b"S",
    b"T",
    b"b",
    b"n",
    b"c",
    b"1049",
    b"47",
    b"1047",
    b"25",
    b"2004",
    b"99999",
    b"\r",
    b"\n",
    b"\t",
    b"\x08",
    "日".as_bytes(),
    "é".as_bytes(),
    b"\xe2\x82",
    b"\xff",
    b"\x80",
    b"text",
];

fn random_bytes(rng: &mut Lcg, len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(len);
    while out.len() < len {
        if rng.below(4) == 0 {
            out.push(u8::try_from(rng.below(256)).unwrap_or(0));
        } else {
            let at = usize::try_from(rng.below(TOKENS.len() as u64)).unwrap_or(0);
            if let Some(token) = TOKENS.get(at) {
                out.extend_from_slice(token);
            }
        }
    }
    out
}

#[test]
fn arbitrary_bytes_never_panic_and_keep_the_grid_consistent() {
    // provenance: derived from rule D5 and B2: terminal output is untrusted and the model must
    // not panic on any input. A fixed-seed generator feeds random bytes and token soup in random
    // chunks, with random resizes, and the grid's invariants (row and column counts, cursor and
    // region in range, no half wide characters, scrollback within its limit) are checked.
    for seed in 1..=8_u64 {
        let mut rng = Lcg(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut g = TermGrid::with_scrollback_limit(TermSize::new(40, 12), 50);
        for step in 0..400 {
            let len = usize::try_from(rng.below(300)).unwrap_or(0) + 1;
            let bytes = random_bytes(&mut rng, len);
            for chunk in bytes.chunks(usize::try_from(rng.below(40)).unwrap_or(0) + 1) {
                g.feed(chunk);
            }
            if step % 40 == 0 {
                let cols = u16::try_from(rng.below(90)).unwrap_or(1);
                let rows = u16::try_from(rng.below(40)).unwrap_or(1);
                g.resize(TermSize::new(cols, rows));
            }
            let _ = g.take_replies();
            check(&g);
        }
        // Pathological sizes (no bytes at the largest: each full-screen op is a million cells,
        // slow in a debug build).
        if seed == 1 {
            g.resize(TermSize {
                cols: u16::MAX,
                rows: u16::MAX,
            });
            assert_eq!(g.size(), TermSize::new(1000, 1000));
        }
        g.resize(TermSize::new(200, 100));
        g.feed(&random_bytes(&mut rng, 500));
        g.resize(TermSize::new(0, 0));
        g.feed(&random_bytes(&mut rng, 500));
        check(&g);
    }
}

#[test]
fn every_short_escape_sequence_is_survived() {
    // provenance: derived from rule D5: all two-byte and three-byte escape openers with every
    // final byte, in a grid of one cell and of a normal size.
    for (cols, rows) in [(1, 1), (80, 24)] {
        let mut g = grid(cols, rows);
        for opener in [
            &b"\x1b"[..],
            b"\x1b[",
            b"\x1b[?",
            b"\x1b[1;2",
            b"\x1b]",
            b"\x1bP",
            b"\x1b(",
        ] {
            for last in 0..=255_u8 {
                g.feed(opener);
                g.feed(&[last]);
                g.feed(b"\x1b\\x");
            }
        }
        check(&g);
    }
}

#[test]
fn the_ignored_byte_count_never_goes_down_and_big_input_is_cheap() {
    // provenance: derived from rule D3: counters only grow. 1 MiB of unknown sequences leaves
    // the parser in a sane state and counts every sequence.
    let mut g = grid(80, 24);
    let unit = b"\x1b[99z";
    let big: Vec<u8> = unit
        .iter()
        .copied()
        .cycle()
        .take(unit.len() * 100_000)
        .collect();
    let mut last = 0;
    for chunk in big.chunks(4096) {
        g.feed(chunk);
        assert!(g.ignored_bytes() >= last);
        last = g.ignored_bytes();
    }
    assert_eq!(g.ignored_sequences(), 100_000);
    assert_eq!(g.ignored_bytes(), 500_000);
    g.feed(b"ok");
    assert_eq!(row(&g, 0), "ok");
}
