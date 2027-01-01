use biosignal_codec::{
    decode,
    trained::{expand, Mode, Model},
    Indexed,
};
use std::io::{sink, Cursor};

fn signal(count: usize) -> Vec<u8> {
    (0..count)
        .flat_map(|i| ((i / 8 + i % 8 * 13) as i16).to_le_bytes())
        .collect()
}

#[test]
fn transport_expands_to_independent_blocks() {
    let mut raw = signal(8 * 10007);
    raw.extend([1, 2, 3]);
    for (mode, tag) in [
        (Mode::Natural, 7),
        (Mode::Ordered, 8),
        (Mode::Eco, 24),
        (Mode::Table, 25),
        (Mode::TableAr, 26),
        (Mode::Rice, 23),
        (Mode::Ans, 15),
    ] {
        let model = Model::train(&signal(8 * 513), 8, mode).unwrap();
        let bytes = model.to_bytes();
        let model = Model::from_bytes(&bytes).unwrap();
        let mut archive = vec![];
        let mut upload = vec![];
        model.encode(&raw[..], &mut archive, 32768, false).unwrap();
        model.encode(&raw[..], &mut upload, 32768, true).unwrap();
        assert_eq!(archive[14], tag);
        let mut expanded = vec![];
        expand(&upload[..], &mut expanded).unwrap();
        assert_eq!(expanded, archive);
        for blob in [&archive, &upload] {
            let mut out = vec![];
            decode(&blob[..], &mut out).unwrap();
            assert_eq!(out, raw);
        }
        let mut reader = Indexed::open(Cursor::new(&expanded)).unwrap();
        let mut buf = [0; 300];
        reader.read_at(32650, &mut buf).unwrap();
        assert_eq!(buf, raw[32650..32950]);
        let first = 4 + bytes.len();
        for pos in [
            4,
            first - 1,
            first + 3,
            first + 7,
            first + 8,
            first + 9,
            upload.len() - 1,
        ] {
            let mut broken = upload.clone();
            broken[pos] ^= 128;
            assert!(expand(&broken[..], sink()).is_err());
            assert!(decode(&broken[..], sink()).is_err());
        }
        assert!(expand(&upload[..upload.len() - 1], sink()).is_err());
        upload.push(0);
        assert!(decode(&upload[..], sink()).is_err());
    }
}

#[test]
fn validate_models_and_raw_fallback() {
    for mode in [
        Mode::Natural,
        Mode::Ordered,
        Mode::Rice,
        Mode::Ans,
        Mode::Eco,
        Mode::Table,
        Mode::TableAr,
    ] {
        assert!(Model::train(&[0; 33], 8, mode).is_err());
        assert!(Model::train(&[], 0, mode).is_err());
        let model = Model::train(&[0; 32], 8, mode).unwrap();
        let mut bytes = model.to_bytes();
        for i in [0, 4, 5, 6, 7, 8, bytes.len() - 1] {
            bytes[i] ^= 255;
            assert!(Model::from_bytes(&bytes).is_err());
            bytes[i] ^= 255;
        }
        bytes.push(0);
        assert!(Model::from_bytes(&bytes).is_err());
        for len in [0, 1, 16, 32, 49, 1024] {
            let raw = vec![0xff; len];
            let mut data = vec![];
            model.encode(&raw[..], &mut data, 32, true).unwrap();
            let mut out = vec![];
            decode(&data[..], &mut out).unwrap();
            assert_eq!(out, raw);
        }
    }
}

#[test]
fn eco_roundtrips_tails_and_exports_bps1() {
    use biosignal_codec::{convert, decode_lossless};
    let raw: Vec<u8> = (0..9000)
        .flat_map(|i| [i16::MIN, i16::MAX, 0, 17, -37][i % 5].to_le_bytes())
        .collect();
    for ch in [1, 3, 8] {
        let training = &raw[..ch * 128];
        assert!(Model::train_eco(training, ch, 2 * ch - 1).is_err());
        let model = Model::train_eco(training, ch, 8192).unwrap();
        for tail in 0..8 {
            let mut archive = vec![];
            model
                .encode(&raw[..], &mut archive, 2 * ch * (256 + tail), false)
                .unwrap();
            assert_eq!(archive[14], 24);
            let mut old = vec![];
            convert::repack(&archive[..], &mut old, 4096, false).unwrap();
            let mut out = vec![];
            decode_lossless(&old[..], &mut out).unwrap();
            assert_eq!(out, raw);
        }
    }
}

#[test]
fn mobile_repack_requires_verified_lossless_layout() {
    use biosignal_codec::{convert::repack_upload, encode_blocks};
    let raw = signal(5000);
    let model = Model::train(&raw, 8, Mode::TableAr).unwrap();
    let mut blob = vec![];
    for (w, ch) in [(2, 4), (4, 8), (2, 8)] {
        blob.clear();
        encode_blocks(&raw[..], &mut blob, w, ch, 32768, false).unwrap();
        let mut uploaded = vec![];
        let result = repack_upload(&blob[..], &mut uploaded, 4096, &model);
        if w == 2 && ch == 8 {
            result.unwrap();
            let mut out = vec![];
            decode(&uploaded[..], &mut out).unwrap();
            assert_eq!(out, raw);
        } else {
            assert!(result.is_err());
        }
    }
    *blob.last_mut().unwrap() ^= 1;
    assert!(repack_upload(&blob[..], sink(), 4096, &model).is_err());
}

#[test]
fn archive_mixes_temporal_and_eco_blocks() {
    use biosignal_codec::convert;
    let cap = 65536;
    let mut raw = Vec::new();
    let mut seed = 123u32;
    let mut sample = 0i16;
    let mut slope = 0i16;
    for _ in 0..cap / 2 {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        slope = slope * 15 / 16 + (seed % 31) as i16 - 15;
        sample = sample.wrapping_add(slope);
        raw.extend(sample.to_le_bytes());
    }
    raw.resize(2 * cap, 0);
    raw.extend([1, 2, 3]);
    let eco = Model::train_eco(&raw[..cap], 1, cap).unwrap();
    let mut base = vec![];
    eco.encode(&raw[..], &mut base, cap, true).unwrap();
    let archive = eco.into_archive().unwrap();
    let bytes = archive.to_bytes();
    let model = Model::from_bytes(&bytes).unwrap();
    let mut blob = vec![];
    model.encode(&raw[..], &mut blob, cap, true).unwrap();
    assert!(blob.len() < base.len());
    let first = 4 + bytes.len();
    let m = u32::from_le_bytes(blob[first + 4..first + 8].try_into().unwrap()) as usize;
    assert_eq!(blob[first + 8], 27);
    assert_eq!(blob[first + 9 + m + 8], 24);
    let mut expanded = vec![];
    expand(&blob[..], &mut expanded).unwrap();
    let mut reader = Indexed::open(Cursor::new(&expanded)).unwrap();
    let mut buf = [0; 300];
    reader.read_at((cap - 100) as u64, &mut buf).unwrap();
    assert_eq!(buf, raw[cap - 100..cap + 200]);
    let mut migrated = vec![];
    convert::repack_upload(&expanded[..], &mut migrated, cap, &model).unwrap();
    assert_eq!(migrated, blob);
    for order in [0, 25, 255] {
        blob[first + 9] = order;
        assert!(decode(&blob[..], sink()).is_err());
        assert!(expand(&blob[..], sink()).is_err());
    }
    assert!(Model::train(&raw[..cap], 1, Mode::Natural)
        .unwrap()
        .into_archive()
        .is_err());
}
