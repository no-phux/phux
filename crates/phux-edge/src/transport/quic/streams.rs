//! Terminal streams on a QUIC connection: accept and bind them, then pump their frames under provenance and budget checks.

use super::io;

/// Fill `buf` from the stream: `Ok(true)` when filled, `Ok(false)` on a clean
/// finish before any byte (EOF at a boundary), `UnexpectedEof` on a partial
/// read, `Err` on a transport error.
pub(super) async fn read_exact_quic(
    recv: &mut quinn::RecvStream,
    buf: &mut [u8],
) -> io::Result<bool> {
    match recv.read_exact(buf).await {
        Ok(()) => Ok(true),
        Err(quinn::ReadExactError::FinishedEarly(0)) => Ok(false),
        Err(quinn::ReadExactError::FinishedEarly(_)) => Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "QUIC stream finished during a framed value",
        )),
        Err(err) => Err(io::Error::other(err)),
    }
}
