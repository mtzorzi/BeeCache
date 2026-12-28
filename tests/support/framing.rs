//! Shared stable and nightly parser conformance checks.
use super::resp2::{Decoder, Error};

type Frames = Vec<Vec<Vec<u8>>>;

fn decode(wire: &[u8], chunk: usize, limit: usize) -> (Frames, Result<(), Error>) {
    let mut parser = Decoder::new(limit, 16);
    let mut frames = Vec::new();
    for mut input in wire.chunks(chunk) {
        while !input.is_empty() {
            let before = input.len();
            match parser.decode(&mut input) {
                Ok(Some(args)) => {
                    assert!((1..=16).contains(&args.len()));
                    assert!(input.len() < before);
                    frames.push(args.into_iter().map(|v| v.to_vec()).collect());
                }
                Ok(None) => assert!(input.is_empty()),
                Err(error) => return (frames, Err(error)),
            }
        }
    }
    (frames, parser.finish())
}

pub fn exercise(data: &[u8]) {
    let chunk = 1 + data.len() % 31;
    let limit = 1 << 20;
    let whole = decode(data, data.len().max(1), limit);
    assert!(whole == decode(data, 1, limit));
    assert!(whole == decode(data, chunk, limit));

    // Build an independent binary frame and verify exact budget and EOF.
    let mut wire = b"*3\r\n$3\r\nSET\r\n$".to_vec();
    wire.extend_from_slice(data.len().to_string().as_bytes());
    wire.extend_from_slice(b"\r\n");
    wire.extend_from_slice(data);
    wire.extend_from_slice(b"\r\n$0\r\n\r\n");
    let size = wire.len();
    let first = vec![b"SET".to_vec(), data.to_vec(), Vec::new()];
    assert_eq!(decode(&wire, chunk, size - 1).1, Err(Error::FrameTooLarge));
    assert_eq!(
        decode(&wire[..size - 1], chunk, size).1,
        Err(Error::Truncated)
    );
    wire.extend_from_slice(b"*1\r\n$4\r\nPING\r\n");
    let (frames, end) = decode(&wire, chunk, size);
    assert!(end.is_ok() && frames == [first, vec![b"PING".to_vec()]]);
}
