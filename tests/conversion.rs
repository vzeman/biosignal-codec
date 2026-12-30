use biosignal_codec::{convert, decode, decode_lossless, encode, Indexed};
use std::io::{sink, Cursor};
#[test]
fn auto_transcode() {
    for width in [2, 4] {
        let mut raw = Vec::new();
        for i in 0..300001 {
            for v in [(i as f32 * 0.06).sin() * 2000., 2.] {
                if width == 4 {
                    raw.extend(v.to_le_bytes())
                } else {
                    raw.extend((v as i16).to_le_bytes())
                }
            }
        }
        let mut src = vec![];
        encode(&raw[..], &mut src, width, 2).unwrap();
        let run = |x: &[u8], out: &mut Vec<u8>, limit| {
            if width == 4 {
                convert::f32(x, out, limit, 15360)
            } else {
                convert::i16(x, out, limit)
            }
        };
        for limit in [0, 50] {
            let mut dst = vec![];
            run(&src, &mut dst, limit).unwrap();
            let mut bytes = vec![];
            decode(&dst[..], &mut bytes).unwrap();
            assert_eq!(bytes.len(), raw.len());
            if limit == 0 {
                assert_eq!(raw, bytes)
            } else if width == 4 {
                assert!(dst.len() < src.len());
                for (a, b) in raw.chunks(15360 * 8).zip(bytes.chunks(15360 * 8)) {
                    let vals = |buf: &[u8]| {
                        buf.as_chunks::<8>()
                            .0
                            .iter()
                            .map(|p| {
                                assert_eq!(&p[4..], &2f32.to_le_bytes());
                                f32::from_le_bytes(p[..4].try_into().unwrap()) as f64
                            })
                            .collect::<Vec<_>>()
                    };
                    let x = vals(a);
                    let avg = x.iter().sum::<f64>() / x.len() as f64;
                    let energy = x.iter().map(|v| (v - avg).powi(2)).sum::<f64>();
                    assert!(
                        x.iter()
                            .zip(vals(b))
                            .map(|(v, u)| (v - u).powi(2))
                            .sum::<f64>()
                            <= energy * 0.005f64.powi(2)
                    );
                }
            }
            let mut index = Indexed::open(Cursor::new(&dst)).unwrap();
            assert_eq!(index.loss_basis_points(), Some(limit));
            let mut part = [0; 45];
            index.read_at(1048560, &mut part).unwrap();
            assert_eq!(part, bytes[1048560..1048605]);
            assert!(decode_lossless(&dst[..], sink()).is_err());
            assert!(run(&dst, &mut vec![], limit).is_err());
            for i in [0, 4, 6, 12, 39, dst.len() - 1] {
                dst[i] ^= 1;
                assert!(decode(&dst[..], sink()).is_err());
                assert!(Indexed::open(Cursor::new(&dst)).is_err());
                dst[i] ^= 1;
            }
        }
        src.pop();
        assert!(run(&src, &mut vec![], 50).is_err());
    }
}
#[test]
fn invalid_layout_and_nonfinite() {
    let mut x = vec![];
    let values = [f32::NAN, 1., 2., 3., -0., f32::INFINITY];
    let raw: Vec<_> = values.into_iter().flat_map(f32::to_le_bytes).collect();
    encode(&raw[..], &mut x, 4, 1).unwrap();
    let mut dst = vec![];
    convert::f32(&x[..], &mut dst, 50, 6).unwrap();
    let mut out = vec![];
    decode(&dst[..], &mut out).unwrap();
    assert_eq!(out, raw);
    assert!(convert::i16(&x[..], sink(), 50).is_err());
    for frames in [0, usize::MAX] {
        assert!(convert::f32(&x[..], sink(), 50, frames).is_err())
    }
    assert!(convert::f32(&x[..], sink(), 10001, 6).is_err());
}
#[test]
fn exact_prefix() {
    let mut x = b"prefix!".to_vec();
    x.extend([0; 800]);
    let mut src = vec![];
    encode(&x[..], &mut src, 4, 1).unwrap();
    let mut dst = vec![];
    convert::f32_payload(&src[..], &mut dst, 50, 10, 2, 7).unwrap();
    let mut out = vec![];
    decode(&dst[..], &mut out).unwrap();
    assert_eq!(x, out);
    let mut index = Indexed::open(Cursor::new(&dst)).unwrap();
    index.read_at(0, &mut out).unwrap();
    assert_eq!(x, out);
    assert!(convert::f32_payload(&src[..], sink(), 50, 10, 2, 8).is_err());
}
