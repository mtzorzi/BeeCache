use beecache::resp2;
#[path = "support/framing.rs"]
mod framing;

#[test]
fn generated_binary_frames_and_fragmentation() {
    let mut data = Vec::new();
    for byte in 0..=255 {
        framing::exercise(&data);
        data.push(byte);
    }
    framing::exercise(&data);
    for example in [
        b"*1\r\n$4\r\nPING\r\n*1\r\n$0\r\n\r\n".as_slice(),
        b"*2\r\n$3\r\nGET\r\n$3\r\n\0\r\n\r\n",
        b"*0\r\n",
        b"*17\r\n",
        b"*1\r\n$-1\r\n",
        b"*1\r\n$3\r\nab",
        b"*1\r\n$0\r\n\r\n*",
    ] {
        framing::exercise(example);
    }
}
