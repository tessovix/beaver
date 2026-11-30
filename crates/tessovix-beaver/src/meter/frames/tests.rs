//! Frame rules. All data here is invented.

use std::io::Read;

use ruzstd::encoding::{CompressionLevel, compress_to_vec};

use super::Frames;

fn frame(text: &[u8]) -> Vec<u8> {
    compress_to_vec(text, CompressionLevel::Fastest)
}

/// The bytes that come out, and true if the stream ended without an error.
fn decode(data: &[u8]) -> (Vec<u8>, bool) {
    let mut out = Vec::new();
    let ok = Frames::new(data).read_to_end(&mut out).is_ok();
    (out, ok)
}

/// More than one block of text that does not repeat in a short distance.
fn long_text() -> Vec<u8> {
    (0..60_000)
        .flat_map(|n: u32| format!("line {n}\n").into_bytes())
        .collect()
}

#[test]
fn all_frames_make_one_stream() {
    let long = long_text();
    let data = [frame(b"one\n"), frame(b""), frame(&long), frame(b"two\n")].concat();
    let (out, ok) = decode(&data);
    assert!(ok);
    assert_eq!(out, [&b"one\n"[..], &long, b"two\n"].concat());
    assert_eq!(decode(b""), (Vec::new(), true));
}

#[test]
fn a_skippable_frame_holds_no_data() {
    let skip = [&[0x50, 0x2A, 0x4D, 0x18, 3, 0, 0, 0][..], b"xyz"].concat();
    let data = [frame(b"one\n"), skip.clone(), frame(b"two\n")].concat();
    assert_eq!(decode(&data), (b"one\ntwo\n".to_vec(), true));
    assert!(!decode(&skip[..skip.len() - 1]).1);
}

#[test]
fn a_truncated_frame_is_an_error_after_the_good_frames() {
    let first = frame(b"one\n");
    let second = frame(&long_text());
    // In the magic number, in the header, in a block, and 1 byte before the end.
    for keep in [2, 5, second.len() / 2, second.len() - 1] {
        let data = [first.as_slice(), &second[..keep]].concat();
        let (out, ok) = decode(&data);
        assert!(!ok, "{keep}");
        assert!(out.starts_with(b"one\n"), "{keep}");
        assert!(out.len() < 4 + long_text().len(), "{keep}");
    }
}

#[test]
fn bytes_that_are_no_frame_are_an_error() {
    let data = [frame(b"one\n"), b"{\"type\":\"session\"}\n".to_vec()].concat();
    assert_eq!(decode(&data), (b"one\n".to_vec(), false));
}

#[test]
fn a_wrong_checksum_is_an_error() {
    let mut data = frame(b"one\n");
    // Bit 2 of the frame header descriptor: the frame ends with a checksum.
    assert_eq!(data[4] & 0x04, 0x04);
    if let Some(last) = data.last_mut() {
        *last ^= 0xFF;
    }
    assert!(!decode(&data).1);
}

#[test]
fn a_frame_with_a_very_large_window_is_an_error() {
    // Magic number, descriptor 0, then a window of 64 MiB, then an empty last block.
    let data = [0x28, 0xB5, 0x2F, 0xFD, 0x00, 16 << 3, 0x01, 0x00, 0x00];
    assert!(!decode(&data).1);
    let small = [0x28, 0xB5, 0x2F, 0xFD, 0x00, 15 << 3, 0x01, 0x00, 0x00];
    assert_eq!(decode(&small), (Vec::new(), true));
}
