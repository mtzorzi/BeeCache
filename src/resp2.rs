//! RESP2 request framing and reply encoding for the supported commands.
//! Requests are nonempty arrays of non-null bulk strings. See
//! <https://redis.io/docs/latest/develop/reference/protocol-spec/>.

use bytes::{BufMut, Bytes, BytesMut};
use std::fmt::Write;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    InvalidFrame,
    TooManyArguments,
    FrameTooLarge,
    Truncated,
    InvalidLine,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::InvalidFrame => "invalid RESP2 request",
            Self::TooManyArguments => "too many arguments",
            Self::FrameTooLarge => "request exceeds the wire size limit",
            Self::Truncated => "unexpected EOF inside a request",
            Self::InvalidLine => "line contains CR or LF",
        })
    }
}
impl std::error::Error for Error {}

#[derive(Default)]
enum State {
    #[default]
    Array,
    Bulk,
    Length {
        value: usize,
        digits: usize,
    },
    LineEnd(usize),
    Data(usize),
    DataCr,
    DataLf,
}

/// Keep one decoder per connection. Close the connection on a framing error.
/// The byte budget includes headers and terminators and resets per request.
pub struct Decoder {
    max_bytes: usize,
    max_args: usize,
    used: usize,
    count: usize,
    state: State,
    args: Vec<Bytes>,
    payload: BytesMut,
}

impl Decoder {
    pub fn new(max_bytes: usize, max_args: usize) -> Self {
        Self {
            max_bytes,
            max_args,
            used: 0,
            count: 0,
            state: State::Array,
            args: Vec::new(),
            payload: BytesMut::new(),
        }
    }

    /// Advances input only through the first request. None means more bytes
    /// are needed. Payloads own their storage independently of the read buffer.
    pub fn decode(&mut self, input: &mut &[u8]) -> Result<Option<Vec<Bytes>>, Error> {
        while !input.is_empty() {
            if let State::Data(left) = self.state {
                let n = left.min(input.len());
                self.payload.extend_from_slice(&input[..n]);
                *input = &input[n..];
                self.used += n;
                self.state = if n == left {
                    State::DataCr
                } else {
                    State::Data(left - n)
                };
                continue;
            }
            if self.used == self.max_bytes {
                return Err(Error::FrameTooLarge);
            }
            let byte = input[0];
            *input = &input[1..];
            self.used += 1;
            self.state = match self.state {
                State::Array if byte == b'*' => State::Length {
                    value: 0,
                    digits: 0,
                },
                State::Bulk if byte == b'$' => State::Length {
                    value: 0,
                    digits: 0,
                },
                State::Length { value, digits } if byte.is_ascii_digit() && digits < 20 => {
                    let value = value
                        .checked_mul(10)
                        .and_then(|v| v.checked_add(usize::from(byte - b'0')))
                        .ok_or(Error::FrameTooLarge)?;
                    State::Length {
                        value,
                        digits: digits + 1,
                    }
                }
                State::Length { value, digits } if byte == b'\r' && digits > 0 => {
                    State::LineEnd(value)
                }
                State::LineEnd(n) if byte == b'\n' => {
                    let remaining = self.max_bytes - self.used;
                    if self.count == 0 {
                        if n == 0 {
                            return Err(Error::InvalidFrame);
                        }
                        if n > self.max_args {
                            return Err(Error::TooManyArguments);
                        }
                        // Even an empty bulk string needs six wire bytes.
                        if n > remaining / 6 {
                            return Err(Error::FrameTooLarge);
                        }
                        self.count = n;
                        State::Bulk
                    } else {
                        if n.checked_add(2).is_none_or(|size| size > remaining) {
                            return Err(Error::FrameTooLarge);
                        }
                        if n == 0 {
                            State::DataCr
                        } else {
                            State::Data(n)
                        }
                    }
                }
                State::DataCr if byte == b'\r' => State::DataLf,
                State::DataLf if byte == b'\n' => {
                    self.args.push(std::mem::take(&mut self.payload).freeze());
                    if self.args.len() == self.count {
                        self.used = 0;
                        self.count = 0;
                        self.state = State::Array;
                        return Ok(Some(std::mem::take(&mut self.args)));
                    }
                    State::Bulk
                }
                _ => return Err(Error::InvalidFrame),
            };
        }
        if self.used > 0 && self.used == self.max_bytes {
            return Err(Error::FrameTooLarge);
        }
        Ok(None)
    }

    /// Call when the peer closes its write side.
    pub fn finish(self) -> Result<(), Error> {
        if self.used == 0 {
            Ok(())
        } else {
            Err(Error::Truncated)
        }
    }
}

/// Supported RESP2 replies.
pub enum Reply<'a> {
    Simple(&'a str),
    Error(&'a str),
    Integer(i64),
    Bulk(Option<&'a [u8]>),
    Values(&'a [Option<Bytes>]),
}

impl Reply<'_> {
    /// Append one reply. Invalid lines leave the output unchanged.
    pub fn encode(&self, out: &mut BytesMut) -> Result<(), Error> {
        let trailer = b"\r\n";
        match self {
            Self::Simple(line) | Self::Error(line) => {
                if line.contains(['\r', '\n']) {
                    return Err(Error::InvalidLine);
                }
                out.put_u8(if matches!(self, Self::Simple(_)) {
                    b'+'
                } else {
                    b'-'
                });
                out.extend_from_slice(line.as_bytes());
            }
            Self::Integer(n) => write!(out, ":{n}").expect("infallible buffer formatting"),
            Self::Values(values) => {
                write!(out, "*{}\r\n", values.len()).expect("infallible buffer formatting");
                for value in *values {
                    Self::Bulk(value.as_deref()).encode(out)?;
                }
                return Ok(());
            }
            Self::Bulk(None) => out.extend_from_slice(b"$-1"),
            Self::Bulk(Some(data)) => {
                write!(out, "${}\r\n", data.len()).expect("infallible buffer formatting");
                // The variable-length header is already in the buffer.
                // Grow once for the payload and its trailing delimiter.
                out.reserve(data.len() + trailer.len());
                out.extend_from_slice(data);
            }
        }
        out.extend_from_slice(trailer);
        Ok(())
    }
}

#[cfg(test)]
#[path = "resp2/tests.rs"]
mod tests;
