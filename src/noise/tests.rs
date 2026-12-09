use super::*;
#[test]
fn properties() {
    let primitives = [
        Node::OpenSimplex2,
        Node::Perlin,
        Node::Value,
        Node::Cellular {
            mode: CellularReturn::CellValue,
            jitter: 1.,
        },
    ];
    for i in 0..10_000 {
        let p = [
            (i as f64 * 0.173).sin() * 20.,
            (i as f64 * 0.319).cos() * 20.,
            (i as f64 * 0.237).sin() * 20.,
        ];
        for n in &primitives {
            for dim in 2..=3 {
                let eval = |q: [f64; 3]| {
                    if dim == 2 {
                        n.eval2(42, [q[0], q[1]])
                    } else {
                        n.eval3(42, q)
                    }
                };
                let v = eval(p);
                assert!(v.is_finite() && v.abs() <= 1.01, "{n:?} {v}");
                assert_eq!(v.to_bits(), eval(p).to_bits());
                if !matches!(n, Node::Cellular { .. }) {
                    let mut q = p;
                    q[0] += 1e-6;
                    assert!((v - eval(q)).abs() < 0.001);
                }
            }
        }
        if i < 300 {
            for dim in 2..=3 {
                let cell = |mode| {
                    let n = Node::Cellular { mode, jitter: 1. };
                    if dim == 2 {
                        n.eval2(4, [p[0], p[1]])
                    } else {
                        n.eval3(4, p)
                    }
                };
                let a = cell(CellularReturn::F1);
                let b = cell(CellularReturn::F2);
                assert!(a <= b);
                assert!(cell(CellularReturn::F2MinusF1) >= 0.);
            }
        }
    }
    for n in &primitives {
        assert_ne!(
            n.eval3(1, [0.23, 0.43, 0.73]),
            n.eval3(2, [0.23, 0.43, 0.73])
        );
    }
}
#[test]
fn composition_and_batch() {
    let n = Node::Fbm {
        source: Box::new(Node::Perlin),
        octaves: 1,
        lacunarity: 2.,
        gain: 0.5,
    };
    let points: Vec<_> = (0..1000).map(|i| [i as f64 * 0.0123, 0.4, 0.7]).collect();
    for (p, v) in points.iter().zip(n.eval3_batch(5, &points)) {
        assert_eq!(v.to_bits(), Node::Perlin.eval3(5, *p).to_bits());
    }
}
#[test]
fn curl_is_divergence_free() {
    let n = Node::Perlin;
    let h = 0.001;
    let mut div = 0.;
    let mut grad = 0.;
    for i in 0..500 {
        let p = [
            (i as f64 * 0.171).sin() * 5.,
            (i as f64 * 0.231).cos() * 5.,
            (i as f64 * 0.319).sin() * 5.,
        ];
        let mut d = 0.;
        for axis in 0..3 {
            let mut a = p;
            let mut b = p;
            a[axis] += h;
            b[axis] -= h;
            let va = n.curl3(3, a, h);
            let vb = n.curl3(3, b, h);
            for j in 0..3 {
                let g = (va[j] - vb[j]) / (2. * h);
                grad += g.abs();
                if j == axis {
                    d += g;
                }
            }
        }
        div += d.abs();
    }
    assert!(
        div / (500.) <= (grad / 4500.) * 0.01,
        "div {div} grad {grad}"
    );
}
#[test]
fn cellular_continuity_and_operators() {
    let f1 = Node::Cellular {
        mode: CellularReturn::F1,
        jitter: 1.,
    };
    let operators = [
        Node::Billow {
            source: Box::new(Node::Value),
            octaves: 4,
            lacunarity: 2.,
            gain: 0.5,
        },
        Node::Ridged {
            source: Box::new(Node::Perlin),
            octaves: 4,
            lacunarity: 2.,
            gain: 0.5,
            offset: 1.,
            weighting: 2.,
        },
        Node::DomainWarp {
            source: Box::new(Node::Perlin),
            warp: Box::new(Node::Value),
            steps: 3,
            amplitude: 0.5,
        },
    ];
    for i in 0..200 {
        let p = [i as f64 * 0.231, 0.378, 0.432];
        let mut q = p;
        q[0] += 1e-5;
        assert!((f1.eval3(4, p) - f1.eval3(4, q)).abs() <= 1.00001e-5);
        for n in &operators {
            assert!(n.eval2(4, [p[0], p[1]]).is_finite());
            assert!(n.eval3(4, p).is_finite());
        }
    }
}
#[test]
fn perlin_speed() {
    let now = std::time::Instant::now();
    let mut sum = 0.;
    for i in 0..1_000_000 {
        sum += Node::Perlin.eval3(1, [i as f64 * 0.01231, 0.31, 0.72]);
    }
    std::hint::black_box(sum);
    eprintln!("1M Perlin: {:?}", now.elapsed());
}
#[test]
fn glsl_hash_constants_match() {
    for constant in [
        "0x8da6b343u",
        "0xd8163841u",
        "0xcb1ab31fu",
        "0x7feb352du",
        "0x846ca68bu",
    ] {
        assert!(GLSL.contains(constant));
    }
    assert!(!GLSL.contains("#version"));
}
