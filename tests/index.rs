use biosignal_codec::{encode, Indexed};
use std::io::Cursor;
#[test]
fn windows() {
    let data: Vec<_> = (0..650000i32).flat_map(i32::to_le_bytes).collect();
    let mut v = vec![];
    encode(&data[..], &mut v, 4, 3).unwrap();
    let mut index = Indexed::open(Cursor::new(&v)).unwrap();
    for start in [1048500, 0, 2599800, 1048576, 27] {
        let mut buf = [0; 200];
        index.read_at(start as u64, &mut buf).unwrap();
        assert_eq!(&buf, data[start..start + 200].as_ref());
    }
    assert!(index.read_at(u64::MAX, &mut [0]).is_err());
    assert!(index.read_at(index.byte_len(), &mut [0]).is_err());
    assert!(index.read_at(index.byte_len(), &mut []).is_ok());
    drop(index);
    v[14] = 42;
    assert!(Indexed::open(Cursor::new(v)).is_err());
}
