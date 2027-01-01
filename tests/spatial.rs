use biosignal_codec::{convert, decode, decode_lossless, encode_blocks, encode_spatial, Indexed};
use std::io::{sink, Cursor};

fn signal() -> Vec<u8> {
    let mut seed = 1234567u32;
    let mut raw = Vec::new();
    for _ in 0..9000 {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        let x = seed as i16;
        for c in 0..12i16 {
            let v = if c % 2 == 0 { x } else { x.wrapping_neg() };
            raw.extend(v.wrapping_add(c).to_le_bytes());
        }
    }
    raw
}

#[test]
fn spatial_roundtrip_and_repack() {
    let mut raw = signal();
    raw.extend([1, 2, 3]);
    let mut blob = vec![];
    encode_spatial(&raw[..], &mut blob, 12, 65536).unwrap();
    assert_eq!(&blob[..6], b"BPX1\x02\x0c");
    assert_eq!(blob[14], 7);
    let mut out = vec![];
    decode(&blob[..], &mut out).unwrap();
    assert_eq!(out, raw);
    assert!(decode_lossless(&blob[..], sink()).is_err());
    let mut reader = Indexed::open(Cursor::new(&blob)).unwrap();
    let mut slice = [0; 300];
    reader.read_at(65420, &mut slice).unwrap();
    assert_eq!(slice, raw[65420..65720]);
    let mut legacy = vec![];
    convert::repack(&blob[..], &mut legacy, 65536, false).unwrap();
    let mut back = vec![];
    convert::repack_spatial(&legacy[..], &mut back, 65536).unwrap();
    assert_eq!(back, blob);
    *legacy.last_mut().unwrap() ^= 1;
    assert!(convert::repack_spatial(&legacy[..], sink(), 65536).is_err());
}

#[test]
fn invalid_models_and_legacy_tags() {
    let mut blob = vec![];
    encode_spatial(&signal()[..], &mut blob, 12, 65536).unwrap();
    assert_eq!(blob[14], 7);
    assert_eq!(&blob[15..18], &[0, 1, 0]);
    for (pos, value) in [(2, b'S'), (4, 4), (15, 1), (16, 5), (17, 1), (17, 255)] {
        let mut bad = blob.clone();
        bad[pos] = value;
        assert!(decode(&bad[..], sink()).is_err());
    }
    for end in [15, 16, 17, 18, 19, blob.len() - 1] {
        assert!(decode(&blob[..end], sink()).is_err());
    }
}

#[test]
fn fallback_and_layout() {
    for ch in [1, 2, 64, 255] {
        let raw = vec![0; ch * 100];
        let mut blob = vec![];
        encode_spatial(&raw[..], &mut blob, ch, 65536).unwrap();
        assert_ne!(blob[14], 7);
        let mut out = vec![];
        decode(&blob[..], &mut out).unwrap();
        assert_eq!(raw, out);
    }
    let mut floats = vec![];
    encode_blocks(&[0; 100][..], &mut floats, 4, 1, 65536, false).unwrap();
    assert!(convert::repack_spatial(&floats[..], sink(), 65536).is_err());
    assert!(encode_spatial(&[][..], sink(), 64, 127).is_err());
}

#[test]
fn profiles_never_grow_and_keep_tail() {
    use biosignal_codec::{encode_spatial_with, SpatialMode::*};
    let mut raw = signal();
    raw.truncate(24 * 4099 + 3);
    let mut previous = usize::MAX;
    for mode in [Standard, Tuned, Search, Ordered] {
        let mut blob = vec![];
        encode_spatial_with(&raw[..], &mut blob, 12, 24 * 2049, mode).unwrap();
        assert!(blob.len() <= previous);
        previous = blob.len();
        let mut decoded = vec![];
        decode(&blob[..], &mut decoded).unwrap();
        assert_eq!(decoded, raw);
        let mut copy = vec![];
        convert::repack_spatial_with(&blob[..], &mut copy, 24 * 2049, mode).unwrap();
        assert_eq!(copy, blob);
    }
}

#[test]
fn permutation_validation() {
    // Convert an existing spatial payload to an identity-ordered block.
    let raw = signal();
    let mut blob = vec![];
    encode_spatial(&raw[..], &mut blob, 12, 1048576).unwrap();
    assert_eq!(blob[14], 7);
    blob[14] = 8;
    let m = u32::from_le_bytes(blob[10..14].try_into().unwrap());
    blob[10..14].copy_from_slice(&(m + 12).to_le_bytes());
    blob.splice(15..15, 0u8..12);
    let mut decoded = vec![];
    decode(&blob[..], &mut decoded).unwrap();
    assert_eq!(decoded, raw);
    for invalid in [1, 12, 255] {
        blob[15] = invalid;
        assert!(decode(&blob[..], sink()).is_err());
    }
    blob[15] = 0;
    blob[2] = b'S';
    assert!(decode(&blob[..], sink()).is_err());
}

#[test]
fn ordered_models_restore_original_channels() {
    use biosignal_codec::{encode_spatial_with, SpatialMode};
    // The last channel is a common driver. Earlier channels have independent noise.
    let mut state = 12345u32;
    let mut random = || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state as i16
    };
    let mut raw = vec![];
    for _ in 0..8195 {
        let x = random() / 4;
        for _ in 0..15 {
            raw.extend((x + random() % 25).to_le_bytes());
        }
        raw.extend(x.to_le_bytes());
    }
    let mut blob = vec![];
    encode_spatial_with(&raw[..], &mut blob, 16, 1048576, SpatialMode::Ordered).unwrap();
    assert_eq!(blob[14], 8);
    assert_ne!(blob[15], 0);
    let mut reader = Indexed::open(Cursor::new(&blob)).unwrap();
    let mut out = vec![0; raw.len()];
    reader.read_at(0, &mut out).unwrap();
    assert_eq!(out, raw);
}

#[test]
fn advanced_profiles_roundtrip_and_reject_corruption() {
    use biosignal_codec::{encode_spatial_with, SpatialMode::*};
    let mut raw = Vec::new();
    let mut state = 1234u32;
    for i in 0..4101 {
        for c in 0..8 {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            let x = (10000. * (i as f64 * 0.1 + c as f64).sin()) as i16;
            raw.extend(x.wrapping_add((state % 17) as i16).to_le_bytes());
        }
    }
    raw.extend([1, 2, 3]);
    let mut baseline = vec![];
    encode_spatial_with(&raw[..], &mut baseline, 8, 32784, Tuned).unwrap();
    for mode in [
        Window, Global, Adaptive, Packed, Joint, Wavelet, Ans, JointAns,
    ] {
        let mut blob = vec![];
        encode_spatial_with(&raw[..], &mut blob, 8, 32784, mode).unwrap();
        assert!(blob.len() <= baseline.len());
        let mut out = vec![];
        decode(&blob[..], &mut out).unwrap();
        assert_eq!(out, raw);
        let mut reader = Indexed::open(Cursor::new(&blob)).unwrap();
        let mut window = [0; 300];
        reader.read_at(32650, &mut window).unwrap();
        assert_eq!(window, raw[32650..32950]);
        let mut back = vec![];
        convert::repack(&blob[..], &mut back, 65536, false).unwrap();
        out.clear();
        decode_lossless(&back[..], &mut out).unwrap();
        assert_eq!(out, raw);
        blob[2] = b'S';
        assert!(decode(&blob[..], sink()).is_err());
    }
}

#[test]
fn enhanced_modes_compete_and_repack_exactly() {
    use biosignal_codec::{encode_spatial_with, SpatialMode::*};
    let mut raw = vec![];
    let mut state = 1u32;
    for i in 0..1539 {
        for c in 0..16 {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            let x = if i < 768 { 0 } else { (state as i16) % 8 };
            raw.extend((x + c * 1500i16).to_le_bytes());
        }
    }
    let mut last = usize::MAX;
    for mode in [Global, Adaptive, Packed] {
        let mut blob = vec![];
        encode_spatial_with(&raw[..], &mut blob, 16, 65536, mode).unwrap();
        assert!(blob.len() <= last);
        last = blob.len();
        let mut next = vec![];
        convert::repack_spatial_with(&blob[..], &mut next, 65536, mode).unwrap();
        assert_eq!(blob, next);
        let mut out = vec![];
        decode(&blob[..], &mut out).unwrap();
        assert_eq!(raw, out);
    }
}

#[test]
fn device_frames_are_independent_and_repackable() {
    use biosignal_codec::{encode_spatial_with, SpatialMode::*};
    let mut raw = signal();
    raw.extend([1, 2, 3]);
    let cap = 24 * 256;
    for (mode, tag) in [(Device, 7), (DeviceRice, 23)] {
        let mut blob = vec![];
        encode_spatial_with(&raw[..], &mut blob, 12, cap, mode).unwrap();
        assert_eq!(blob[14], tag);
        let mut reader = Indexed::open(Cursor::new(&blob)).unwrap();
        let mut buf = [0; 300];
        for start in [cap * 16 - 100, raw.len() - 300, cap * 5 - 17, 0] {
            reader.read_at(start as u64, &mut buf).unwrap();
            assert_eq!(buf, raw[start..start + 300]);
        }
        let mut old = vec![];
        convert::repack(&blob[..], &mut old, cap, false).unwrap();
        let mut out = vec![];
        decode_lossless(&old[..], &mut out).unwrap();
        assert_eq!(out, raw);
        let mut back = vec![];
        convert::repack_spatial_with(&old[..], &mut back, cap, mode).unwrap();
        assert_eq!(blob, back);
        *blob.last_mut().unwrap() ^= 1;
        assert!(decode(&blob[..], sink()).is_err());
    }
}

#[test]
fn device_extremes_and_partial_frames() {
    use biosignal_codec::{encode_spatial_with, SpatialMode::*};
    for mode in [Device, DeviceRice] {
        for ch in [1, 8, 255] {
            let raw: Vec<_> = (0..ch * 521)
                .flat_map(|i| {
                    if i / ch % 2 == 0 {
                        i16::MIN.to_le_bytes()
                    } else {
                        0i16.to_le_bytes()
                    }
                })
                .collect();
            for cap in [ch * 4, ch * 1042] {
                let mut blob = vec![];
                encode_spatial_with(&raw[..], &mut blob, ch, cap, mode).unwrap();
                let mut decoded = vec![];
                decode(&blob[..], &mut decoded).unwrap();
                assert_eq!(raw, decoded);
            }
        }
    }
}
