//! Core terrain for the Path workers: its own polygons, with the GPU terrain finish baked into maps.
//! The maps follow the mesh grid, so texels are small around the subject and cliffs do not stretch.
use crate::{
    environment::{TerrainBuilt, TerrainConfig, TerrainShape},
    material::{Surface, display},
    math::V,
};

const ROUGH_SIDE: usize = 1024;
type Pixel = fn(&Surface) -> [u8; 4];
/// Side and content of the glTF base color map, then of the metallic-roughness map.
// shortcut: 8 bits clip albedo at 1, use a float map if a ground or rock color above 1 must survive
pub(super) const MAPS: [(usize, Pixel); 2] = [
    (4096, |s| {
        let [r, g, b] = s.base.map(display);
        [r, g, b, 255]
    }),
    (ROUGH_SIDE, |s| [0, (s.rough * 255.).round() as u8, 0, 255]),
];
// Half a texel of the smaller map: bilinear wrapping then never mixes opposite rims.
const PAD: f64 = 0.5 / ROUGH_SIDE as f64;

/// The vertex rows of `build_terrain_mesh` as a rectangle of `rows` x `cols` cells.
pub(super) struct Grid<'a> {
    built: &'a TerrainBuilt,
    sectors: usize,
    rows: usize,
    cols: usize,
    /// Dunes: straight rows, and the one cell split around vertex 0. None: rings around vertex 0.
    hub: Option<(usize, usize)>,
}

impl<'a> Grid<'a> {
    pub(super) fn new(cfg: &TerrainConfig, built: &'a TerrainBuilt) -> Self {
        let (rings, sectors) = (cfg.rings, cfg.sectors);
        let dunes = cfg.shape == TerrainShape::Dunes;
        Self {
            built,
            sectors,
            rows: rings - usize::from(dunes),
            cols: sectors - usize::from(dunes),
            hub: dunes.then_some((rings / 2 - 1, sectors / 2 - 1)),
        }
    }

    fn source(&self, row: usize, col: usize) -> usize {
        if self.hub.is_some() {
            1 + row * self.sectors + col
        } else if row == 0 {
            0
        } else {
            1 + (row - 1) * self.sectors + col % self.sectors
        }
    }

    /// Vertices as (Core vertex, UV), and Core's triangles over them in Core's order.
    /// Rings repeat their first column, and the center, so UVs never run backwards over the seam.
    #[allow(clippy::type_complexity)]
    pub(super) fn mesh(&self) -> (Vec<(usize, [f64; 2])>, Vec<[usize; 3]>) {
        let pad = |t: f64| PAD + (1. - 2. * PAD) * t;
        let uv = |row: f64, col: f64| {
            let u = col / self.cols as f64;
            let u = if self.hub.is_some() { pad(u) } else { u };
            [u, pad(row / self.rows as f64)]
        };
        let stride = self.cols + 1;
        let mut verts = Vec::with_capacity((self.rows + 1) * stride + 1);
        for row in 0..=self.rows {
            for col in 0..=self.cols {
                verts.push((self.source(row, col), uv(row as f64, col as f64)));
            }
        }
        let mut faces = Vec::with_capacity(2 * self.rows * self.cols + 2);
        for row in 0..self.rows {
            for col in 0..self.cols {
                let a = row * stride + col;
                let (b, c, d) = (a + 1, a + stride, a + stride + 1);
                if self.hub == Some((row, col)) {
                    let hub = verts.len();
                    verts.push((0, uv(row as f64 + 0.5, col as f64 + 0.5)));
                    faces.extend([[a, b, hub], [b, d, hub], [d, c, hub], [c, a, hub]]);
                    continue;
                }
                // Around the ring center a and b are one point, so only the outer half has area.
                if self.hub.is_some() || row > 0 {
                    faces.push([a, b, d]);
                }
                faces.push([a, d, c]);
            }
        }
        (verts, faces)
    }

    /// Core vertices and weights under a UV: the inverse of the UVs in `mesh`.
    fn corners(&self, [u, v]: [f64; 2]) -> [(usize, f64); 5] {
        let unpad = |t: f64| ((t - PAD) / (1. - 2. * PAD)).clamp(0., 1.);
        let x = if self.hub.is_some() { unpad(u) } else { u } * self.cols as f64;
        let y = unpad(v) * self.rows as f64;
        let col = (x as usize).min(self.cols - 1);
        let row = (y as usize).min(self.rows - 1);
        let (p, q) = (x - col as f64, y - row as f64);
        let (a, d, hub) = if self.hub == Some((row, col)) {
            (
                (1. - p - q).max(0.),
                (p + q - 1.).max(0.),
                1. - (p - q).abs() - (1. - p - q).abs(),
            )
        } else {
            (1. - p.max(q), p.min(q), 0.)
        };
        [
            (self.source(row, col), a),
            (self.source(row, col + 1), (p - q).max(0.)),
            (self.source(row + 1, col), (q - p).max(0.)),
            (self.source(row + 1, col + 1), d),
            (0, hub),
        ]
    }

    /// The CPU twin of the GPU terrain shader, at the point and normal the GPU would interpolate.
    fn finish(&self, uv: [f64; 2]) -> Surface {
        let mesh = &self.built.model.meshes[0];
        let corners = self.corners(uv);
        let blend = |values: &[V]| {
            corners
                .iter()
                .fold(V::default(), |sum, &(i, w)| sum + values[i] * w)
        };
        let mut surface = Surface::clay();
        let mut normal = blend(&mesh.normals).unit();
        let eye = normal;
        let point = blend(&mesh.verts);
        self.built
            .paint
            .procedural(0, point, &mut surface, &mut normal, eye, 0., || 1.);
        surface
    }

    /// One square RGBA8 map. ff-path never sets the job thread limit, so use the cores directly.
    #[allow(clippy::chunks_exact_to_as_chunks)]
    pub(super) fn bake(&self, side: usize, pixel: Pixel) -> Vec<u8> {
        let mut out = vec![0; side * side * 4];
        let lanes = std::thread::available_parallelism().map_or(1, |n| n.get());
        let rows = side.div_ceil(lanes);
        std::thread::scope(|scope| {
            for (lane, texels) in out.chunks_mut(rows * side * 4).enumerate() {
                scope.spawn(move || {
                    let at = |i: usize| (i as f64 + 0.5) / side as f64;
                    for (i, texel) in texels.chunks_exact_mut(4).enumerate() {
                        let uv = [at(i % side), at(lane * rows + i / side)];
                        texel.copy_from_slice(&pixel(&self.finish(uv)));
                    }
                });
            }
        });
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::environment::build_terrain_mesh;

    fn built(preset: &str, edit: impl FnOnce(&mut TerrainConfig)) -> (TerrainConfig, TerrainBuilt) {
        let mut cfg = TerrainConfig::preset(preset).unwrap();
        cfg.bake_shadows = false;
        edit(&mut cfg);
        let built = build_terrain_mesh(&cfg, [17., -31.], [0., 1., 0.]);
        (cfg, built)
    }

    #[test]
    fn grid_keeps_core_triangles_and_maps_land_on_them() {
        for preset in ["alpine", "canyon", "valley", "dunes"] {
            for (rings, sectors) in [(12, 24), (13, 25), (12, 25), (13, 24)] {
                let (cfg, built) = built(preset, |c| (c.rings, c.sectors) = (rings, sectors));
                let grid = Grid::new(&cfg, &built);
                let core = &built.model.meshes[0];
                let (verts, faces) = grid.mesh();
                let sources: Vec<_> = faces.iter().map(|f| f.map(|i| verts[i].0)).collect();
                assert_eq!(sources, core.triangles, "{preset} {rings}x{sectors}");
                for face in &faces {
                    // Uneven weights, so a swapped corner or diagonal cannot pass.
                    let weights = [0.2, 0.3, 0.5];
                    let mut uv = [0.; 2];
                    let mut want = V::default();
                    for (&i, w) in face.iter().zip(weights) {
                        let (source, at) = verts[i];
                        uv = [uv[0] + at[0] * w, uv[1] + at[1] * w];
                        want = want + core.verts[source] * w;
                    }
                    let got = grid
                        .corners(uv)
                        .iter()
                        .fold(V::default(), |sum, &(i, w)| sum + core.verts[i] * w);
                    assert!((got - want).len() < 1e-6, "{preset} {got:?} {want:?}");
                }
            }
        }
    }

    #[test]
    fn baked_finish_carries_soil_rock_and_snow_without_shadows() {
        // The flat pad is level: 15% rock in the soil, and half covered above the snow line.
        let pad = |snow: Option<f64>, ground: [f64; 3], rock: [f64; 3]| {
            let (cfg, built) = built("alpine", |c| {
                c.base_y = 1000.;
                c.strata = 0.;
                (c.snow_line, c.ground_color, c.rock_color) = (snow, ground, rock);
            });
            Grid::new(&cfg, &built).finish([0.; 2])
        };
        let near = |got: [f64; 3], want: [f64; 3]| {
            assert!(
                got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-9),
                "{got:?} {want:?}"
            );
        };
        let rock = pad(None, [0.; 3], [0.4, 0.2, 0.1]);
        near(rock.base, [0.06, 0.03, 0.015]);
        assert!((rock.rough - 0.88).abs() < 1e-9 && rock.metal == 0.);
        let soil = pad(None, [0.4, 0.2, 0.1], [0.; 3]).base;
        assert!(soil[0] > 0.85 * 0.84 * 0.4 - 1e-9 && soil[0] < 0.85 * 1.14 * 0.4 + 1e-9);
        let snow = pad(Some(100.), [0.; 3], [0.; 3]);
        near(snow.base, [0.35, 0.36, 0.38]);
        assert!((snow.rough - 0.75).abs() < 1e-9);

        let (cfg, built) = built("dunes", |_| {});
        let map = Grid::new(&cfg, &built).bake(8, MAPS[0].1);
        assert_eq!(map.len(), 8 * 8 * 4);
        assert!(
            map.chunks(4)
                .all(|p| p[0] > p[2] && p[2] > 60 && p[3] == 255)
        );
    }
}
