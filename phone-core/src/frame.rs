//! Length-prefixed frames on the TLS stream.
//!
//! `u32 length (big-endian) | u8 kind | payload`, where `length` counts kind + payload.
//! Control frames carry one JSON message; audio frames carry `u32 seq | Opus packet`.

use crate::{Error, Result};
use serde::de::DeserializeOwned;
use serde::Serialize;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// Largest frame accepted; bigger ones end the connection instead of allocating.
pub const MAX_FRAME: usize = 256 * 1024;

const KIND_CONTROL: u8 = 1;
const KIND_AUDIO: u8 = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Frame {
    Control(Vec<u8>),
    Audio { seq: u32, opus: Vec<u8> },
}

pub async fn write_frame<W: AsyncWrite + Unpin>(w: &mut W, frame: &Frame) -> Result<()> {
    let (kind, head, body): (u8, Option<[u8; 4]>, &[u8]) = match frame {
        Frame::Control(b) => (KIND_CONTROL, None, b),
        Frame::Audio { seq, opus } => (KIND_AUDIO, Some(seq.to_be_bytes()), opus),
    };
    let len = 1 + head.map_or(0, |h| h.len()) + body.len();
    if len > MAX_FRAME {
        return Err(Error::Protocol(format!("frame of {len} bytes is over the {MAX_FRAME} byte limit")));
    }
    let mut buf = Vec::with_capacity(4 + len);
    buf.extend_from_slice(&(len as u32).to_be_bytes());
    buf.push(kind);
    if let Some(h) = head {
        buf.extend_from_slice(&h);
    }
    buf.extend_from_slice(body);
    w.write_all(&buf).await?;
    w.flush().await?;
    Ok(())
}

pub async fn read_frame<R: AsyncRead + Unpin>(r: &mut R) -> Result<Frame> {
    let len = r.read_u32().await? as usize;
    if len == 0 || len > MAX_FRAME {
        return Err(Error::Protocol(format!("bad frame length {len}")));
    }
    let mut buf = vec![0u8; len];
    r.read_exact(&mut buf).await?;
    let body = buf.split_off(1);
    match buf[0] {
        KIND_CONTROL => Ok(Frame::Control(body)),
        KIND_AUDIO if body.len() >= 4 => {
            let seq = u32::from_be_bytes([body[0], body[1], body[2], body[3]]);
            Ok(Frame::Audio { seq, opus: body[4..].to_vec() })
        }
        k => Err(Error::Protocol(format!("unknown frame kind {k}"))),
    }
}

pub async fn send_msg<W: AsyncWrite + Unpin, T: Serialize>(w: &mut W, msg: &T) -> Result<()> {
    let json = serde_json::to_vec(msg).map_err(|e| Error::Protocol(e.to_string()))?;
    write_frame(w, &Frame::Control(json)).await
}

/// Reads the next frame, which must be a control message of type `T`.
pub async fn recv_msg<R: AsyncRead + Unpin, T: DeserializeOwned>(r: &mut R) -> Result<T> {
    match read_frame(r).await? {
        Frame::Control(b) => serde_json::from_slice(&b).map_err(|e| Error::Protocol(format!("bad message: {e}"))),
        Frame::Audio { .. } => Err(Error::Protocol("expected a control message, got audio".into())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn frames_round_trip() {
        let (mut a, mut b) = tokio::io::duplex(1 << 20);
        let frames = [Frame::Control(b"{\"t\":\"ping\",\"n\":1}".to_vec()), Frame::Audio { seq: 42, opus: vec![1, 2, 3] }, Frame::Audio { seq: 0, opus: vec![] }];
        for f in &frames {
            write_frame(&mut a, f).await.unwrap();
        }
        for f in &frames {
            assert_eq!(&read_frame(&mut b).await.unwrap(), f);
        }
    }

    #[tokio::test]
    async fn oversized_and_malformed_frames_are_rejected() {
        let (mut a, mut b) = tokio::io::duplex(1 << 20);
        assert!(write_frame(&mut a, &Frame::Control(vec![0; MAX_FRAME])).await.is_err());
        a.write_all(&((MAX_FRAME as u32) + 1).to_be_bytes()).await.unwrap();
        assert!(read_frame(&mut b).await.is_err(), "length over the limit");

        let (mut a, mut b) = tokio::io::duplex(1024);
        a.write_all(&[0, 0, 0, 2, KIND_AUDIO, 9]).await.unwrap();
        assert!(read_frame(&mut b).await.is_err(), "audio frame too short for its sequence number");
    }
}
