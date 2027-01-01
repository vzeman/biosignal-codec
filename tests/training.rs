use biosignal_codec::{decode, decode_lossless, encode_adaptive, encode_blocks, lossy, Indexed};
use sha2::{Digest, Sha256};
use std::io::{sink, Cursor};

#[test]
fn profiles_and_batch() {
    for width in [1, 2, 3, 4, 8] {
        let data: Vec<_> = (0..100_007usize)
            .map(|i| (i.wrapping_mul(13) ^ (i >> 4)) as u8)
            .collect();
        for extended in [false, true] {
            let mut stream = vec![];
            encode_adaptive(&data[..], &mut stream, width, 3, 65536, extended).unwrap();
            let mut out = vec![];
            decode(&stream[..], &mut out).unwrap();
            assert_eq!(out, data);
            assert_eq!(decode_lossless(&stream[..], sink()).is_ok(), !extended);
            let mut full = Indexed::open(Cursor::new(&stream)).unwrap();
            let idx = full.sidecar().unwrap();
            let digest = Sha256::digest(&idx).into();
            let mut reader = Indexed::open_indexed(Cursor::new(&stream), &idx, digest).unwrap();
            let (mut a, mut b, mut c) = ([0; 250], [0; 800], [0; 10]);
            reader
                .read_many_into(&mut [
                    (65500, &mut a),
                    (65000, &mut b),
                    (2, &mut c),
                    (data.len() as u64, &mut []),
                ])
                .unwrap();
            assert_eq!(a, data[65500..65750]);
            assert_eq!(b, data[65000..65800]);
            assert_eq!(c, data[2..12]);
            assert!(reader
                .read_many_into(&mut [(0, &mut c), (u64::MAX, &mut a)])
                .is_err());
            assert_eq!(c, data[2..12]);
            let mut wrong = idx.clone();
            wrong[12] ^= 1;
            assert!(Indexed::open_indexed(Cursor::new(&stream), &wrong, digest).is_err());
            let mut corrupt = stream.clone();
            corrupt[15] ^= 1;
            let mut lazy = Indexed::open_indexed(Cursor::new(corrupt), &idx, digest).unwrap();
            assert!(lazy.read_at(0, &mut c).is_err());
            assert!(decode(&stream[..stream.len() - 1], sink()).is_err());
        }
    }
}

#[test]
fn adaptive_missing_and_constant() {
    let x: Vec<i16> = (0..20001i32)
        .flat_map(|i| {
            [
                if i == 8999 {
                    i16::MIN
                } else {
                    (i % 13000) as i16
                },
                42,
            ]
        })
        .collect();
    let raw: Vec<_> = x.iter().flat_map(|v| v.to_le_bytes()).collect();
    for bp in [0, 100] {
        let mut stream = vec![];
        lossy::adaptive(&raw[..], &mut stream, 2, bp, 65536).unwrap();
        let mut out = vec![];
        lossy::decode(&stream[..], &mut out).unwrap();
        if bp == 0 {
            assert_eq!(out, raw);
        }
        for (i, pair) in out.chunks_exact(2).enumerate() {
            let v = i16::from_le_bytes(pair.try_into().unwrap());
            assert_eq!(x[i] == i16::MIN, v == i16::MIN);
            if i % 2 == 1 {
                assert_eq!(v, 42);
            }
        }
        let mut full = Indexed::open(Cursor::new(&stream)).unwrap();
        let idx = full.sidecar().unwrap();
        let lazy =
            Indexed::open_indexed(Cursor::new(&stream), &idx, Sha256::digest(&idx).into()).unwrap();
        assert_eq!(lazy.loss_basis_points(), Some(bp));
    }
}
#[test]
fn caps() {
    for cap in [0, 3, 1048577] {
        assert!(encode_blocks(&[][..], sink(), 2, 2, cap, false).is_err());
        assert!(lossy::adaptive(&[][..], sink(), 2, 0, cap).is_err());
    }
    let mut stream = vec![];
    encode_blocks(&[][..], &mut stream, 2, 2, 4, true).unwrap();
    let idx = Indexed::open(Cursor::new(&stream))
        .unwrap()
        .sidecar()
        .unwrap();
    assert_eq!(
        Indexed::open_indexed(Cursor::new(&stream), &idx, Sha256::digest(&idx).into())
            .unwrap()
            .byte_len(),
        0
    );
}

#[test]
fn migrate_exact_only() {
    use biosignal_codec::convert::repack;
    let input: Vec<u8> = (0..100_001i32).flat_map(i32::to_le_bytes).collect();
    let mut legacy = vec![];
    encode_blocks(&input[..], &mut legacy, 4, 3, 4096, false).unwrap();
    let mut extended = vec![];
    repack(&legacy[..], &mut extended, 65536, true).unwrap();
    let mut back = vec![];
    repack(&extended[..], &mut back, 4096, false).unwrap();
    assert_eq!(back, legacy);
    let mut lossy = vec![];
    lossy::encode(&input[..], &mut lossy, 2, 100).unwrap();
    assert!(repack(&lossy[..], sink(), 4096, false).is_err());
    *legacy.last_mut().unwrap() ^= 1;
    assert!(repack(&legacy[..], sink(), 4096, true).is_err());
}

#[test]
fn extended_cannot_be_smuggled_into_legacy() {
    let mut stream = vec![];
    encode_blocks(&[1, 2, 3, 4][..], &mut stream, 2, 1, 4, false).unwrap();
    for tag in [4, 5, 6, 10, 12, 13, 14, 18, 20, 21, 22] {
        stream[14] = tag;
        assert!(decode(&stream[..], sink()).is_err());
    }
}
