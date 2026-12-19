// Port of MarkovJunior SymmetryHelper.cs, Copyright (C) 2022 Maxim Gumin, MIT.
use super::*;

pub(crate) fn get(is2d: bool, name: Option<&str>, default: Sym) -> R<Sym> {
    let Some(name) = name else { return Ok(default) };
    Ok(match (is2d, name) {
        (_, "()") => 1,
        (_, "(x)") => 3,
        (_, "(xy)") => 0xff,
        (true, "(y)") => 0x21,
        (true, "(x)(y)") => 0x33,
        (true, "(xy+)") => 0x55,
        (false, "(z)") => 1 | (1 << 17),
        (false, "(xyz+)") => 0x5555_5555_5555,
        (false, "(xyz)") => 0xffff_ffff_ffff,
        _ => {
            return Err(format!(
                "unknown {}D symmetry {name}",
                if is2d { 2 } else { 3 }
            ));
        }
    })
}

// Order matters: the seeded interpreter chooses matches by position. Each
// rotation is followed by its reflection. Keep duplicates when equal is false.
pub(crate) fn variants<T>(
    v: T,
    is2d: bool,
    sym: Sym,
    rotate: impl Fn(&T) -> T,
    reflect: impl Fn(&T) -> T,
    turn: impl Fn(&T) -> T,
    equal: impl Fn(&T, &T) -> bool,
) -> Vec<T> {
    let mask = sym & if is2d { 0xff } else { 0xffff_ffff_ffff };
    if mask <= 1 {
        return if mask == 1 { vec![v] } else { Vec::new() };
    }
    let count = (64 - mask.leading_zeros() as usize).div_ceil(2);
    let mut rotations = Vec::with_capacity(count);
    rotations.push(v);
    for i in 1..count {
        let next = match i {
            1..=3 => rotate(&rotations[i - 1]),
            4..=15 => turn(&rotations[i - 4]),
            16..=19 => rotate(&rotations[i - 12]),
            _ => rotate(&rotations[i - 8]),
        };
        rotations.push(next);
    }
    let mut result = Vec::with_capacity(mask.count_ones() as usize);
    for (i, item) in rotations.into_iter().enumerate() {
        let pair = mask >> (2 * i);
        let reflected = (pair & 2 != 0).then(|| reflect(&item));
        if pair & 1 != 0 && !result.iter().any(|other| equal(other, &item)) {
            result.push(item);
        }
        if let Some(r) = reflected
            && !result.iter().any(|other| equal(other, &r))
        {
            result.push(r);
        }
    }
    result
}

#[test]
fn subgroup_order_and_duplicates() {
    let orbit = |flat, name, v| {
        variants(
            v,
            flat,
            get(flat, Some(name), 0).unwrap(),
            |&[x, y, z]: &[i32; 3]| [y, -x, z],
            |&[x, y, z]| [-x, y, z],
            |&[x, y, z]| [z, y, -x],
            PartialEq::eq,
        )
    };
    let p = [1, 2, 3];
    assert_eq!(orbit(true, "(y)", p), [p, [1, -2, 3]]);
    assert_eq!(orbit(false, "(z)", p), [p, [1, 2, -3]]);
    let cube = orbit(false, "(xyz)", p);
    assert_eq!(cube.len(), 48);
    assert_eq!(cube[32], [2, -3, -1]);
    assert_eq!(cube[40], [2, 3, 1]);
    assert_eq!(
        orbit(false, "(xyz+)", p),
        cube.into_iter().step_by(2).collect::<Vec<_>>()
    );
    assert_eq!(orbit(false, "(xyz)", [0; 3]), [[0; 3]]);
    assert_eq!(
        variants(0, true, !0, |_| 0, |_| 0, |_| unreachable!(), |_, _| false),
        [0; 8]
    );
    assert!(get(true, Some("(xyz)"), !0).is_err());
}
