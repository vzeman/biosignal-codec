//! Reversible temporal transforms of spatial errors. All samples wrap at i16.
pub(crate) fn fit(row: &[i16]) -> [i8; 2] {
    let (mut aa, mut ab, mut bb, mut ay, mut by) = (1., 0., 1., 0., 0.);
    let (mut a, mut b) = (0., 0.);
    for &v in row {
        let y = f64::from(v);
        aa += a * a;
        ab += a * b;
        bb += b * b;
        ay += a * y;
        by += b * y;
        b = a;
        a = y;
    }
    let det = aa * bb - ab * ab;
    if det <= 0. {
        return [0, 0];
    }
    [ay * bb - by * ab, by * aa - ay * ab].map(|x| (x * 64. / det).round().clamp(-128., 127.) as i8)
}

pub(crate) fn ar(row: &mut [i16], q: [i8; 2], inverse: bool) {
    let (mut a, mut b) = (0, 0);
    for x in row {
        let p = ((a * i32::from(q[0]) + b * i32::from(q[1]) + 32) >> 6) as i16;
        let orig = *x;
        *x = if inverse {
            orig.wrapping_add(p)
        } else {
            orig.wrapping_sub(p)
        };
        b = a;
        a = i32::from(if inverse { *x } else { orig });
    }
}

// One level of 5/3 integer lifting with replicated boundary samples.
fn wave(row: &mut [i16], buf: &mut [i16], inverse: bool) {
    if row.len() < 2 {
        return;
    }
    let (even, odd) = buf.split_at_mut(row.len().div_ceil(2));
    if inverse {
        buf_copy(row, even, odd);
    } else {
        for (i, pair) in row.chunks(2).enumerate() {
            even[i] = pair[0];
            if pair.len() == 2 {
                odd[i] = pair[1];
            }
        }
    }
    let predict = |e: &[i16], d: &mut [i16]| {
        for (i, x) in d.iter_mut().enumerate() {
            let p = ((i32::from(e[i]) + i32::from(e[(i + 1).min(e.len() - 1)])) >> 1) as i16;
            *x = if inverse {
                x.wrapping_add(p)
            } else {
                x.wrapping_sub(p)
            };
        }
    };
    if !inverse {
        predict(even, odd);
    }
    for (i, x) in even.iter_mut().enumerate() {
        let u = ((i32::from(odd[i.saturating_sub(1)]) + i32::from(odd[i.min(odd.len() - 1)]) + 2)
            >> 2) as i16;
        *x = if inverse {
            x.wrapping_sub(u)
        } else {
            x.wrapping_add(u)
        };
    }
    if inverse {
        predict(even, odd);
        for (i, v) in row.iter_mut().enumerate() {
            *v = if i % 2 == 0 { even[i / 2] } else { odd[i / 2] };
        }
    } else {
        row.copy_from_slice(buf);
    }
}
fn buf_copy(row: &[i16], even: &mut [i16], odd: &mut [i16]) {
    even.copy_from_slice(&row[..even.len()]);
    odd.copy_from_slice(&row[even.len()..]);
}

pub(super) fn apply(
    planes: &mut [u8],
    frames: usize,
    mut weights: Option<&mut [u8]>,
    inverse: bool,
) {
    let mut row = vec![0; frames];
    let mut buf = vec![0; frames];
    for (c, p) in planes.chunks_exact_mut(frames * 2).enumerate() {
        let (lo, hi) = p.split_at_mut(frames);
        for i in 0..frames {
            let v = u16::from_le_bytes([lo[i], hi[i]]);
            row[i] = ((v >> 1) as i16) ^ -((v & 1) as i16);
        }
        if let Some(q) = weights.as_deref_mut() {
            let pair = &mut q[2 * c..2 * c + 2];
            if !inverse {
                pair.copy_from_slice(&fit(&row).map(|v| v as u8));
            }
            ar(&mut row, [pair[0] as i8, pair[1] as i8], inverse);
        } else {
            wave(&mut row, &mut buf, inverse);
        }
        for (i, &v) in row.iter().enumerate() {
            [lo[i], hi[i]] = ((v << 1) ^ (v >> 15)).to_le_bytes();
        }
    }
}

#[test]
fn wrap_and_boundaries() {
    for n in 1..129 {
        let x: Vec<_> = (0..n * 6).map(|i| (i * 137 + i / 3) as u8).collect();
        for linear in [false, true] {
            let mut y = x.clone();
            let mut q = [0; 6];
            for inverse in [false, true] {
                apply(&mut y, n, linear.then_some(&mut q), inverse);
            }
            assert_eq!(x, y);
        }
    }
}
