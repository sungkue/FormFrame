// Meadow (M) and forest (F) compete in a small periodic neighbourhood.
// Keep only the resulting canopy mask. Instance locations remain continuous.
const SIDE: usize = 40;
const STANDS: &str = r#"<sequence values="MF">
  <convolution neighborhood="Moore" steps="1">
    <rule in="M" out="F" p="0.53"/>
  </convolution>
  <convolution neighborhood="Moore" periodic="True" steps="6">
    <rule in="M" out="F" values="F" sum="5..8"/>
    <rule in="F" out="M" values="M" sum="5..8"/>
  </convolution>
</sequence>"#;

pub(super) struct Forest(Vec<u8>);

impl Forest {
    pub(super) fn build(seed: f64) -> Result<Self, String> {
        let mut rng = super::SplitMix::new(seed.to_bits() ^ 0x4341_4e4f_5059);
        let assets = crate::mjcore::Assets::new(std::path::Path::new("."));
        let mut program = crate::mjcore::Program::load(STANDS, [SIDE, SIDE, 1], &assets)?;
        let ctx = program.run(rng.next_u64() as i32, 8, false)?;
        Ok(Self(ctx.grid.state.clone()))
    }

    pub(super) fn accept(&self, u: f64, v: f64, draw: f64) -> bool {
        let coord = |s: f64| ((s + 1.) * (0.5 * (SIDE - 1) as f64)).clamp(0., (SIDE - 1) as f64);
        let (x, z) = (coord(u), coord(v));
        let (i, j) = ((x as usize).min(SIDE - 2), (z as usize).min(SIDE - 2));
        let (tx, tz) = (x - i as f64, z - j as f64);
        let row = |n: usize| {
            let a = self.0[n] as f64;
            a + (self.0[n + 1] as f64 - a) * tx
        };
        let start = j * SIDE + i;
        let canopy = row(start) * (1. - tz) + row(start + SIDE) * tz;
        // A sparse fringe keeps clearings from looking like hard cutouts.
        draw < 0.05 + 0.91 * canopy
    }
}

#[test]
#[allow(clippy::chunks_exact_to_as_chunks)]
fn stands_repeat_and_leave_clearings() {
    let f = Forest::build(42.).unwrap();
    assert_eq!(f.0, Forest::build(42.).unwrap().0);
    assert_ne!(f.0, Forest::build(43.).unwrap().0);
    let filled = f.0.iter().filter(|&&v| v == 1).count();
    assert!((SIDE * SIDE * 2 / 5..SIDE * SIDE * 4 / 5).contains(&filled));
    let pairs = f.0.chunks_exact(SIDE).flat_map(|r| r.windows(2));
    assert!(pairs.filter(|p| p[0] == p[1]).count() > SIDE * (SIDE - 1) * 3 / 4);
    for x in [-1., 1.] {
        assert!(f.accept(x, x, 0.));
        assert!(!f.accept(x, x, 0.99));
    }
}
