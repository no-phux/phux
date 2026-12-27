//! Typed-input streams (`HELLO_OK.TYPED_STREAM`, `docs/protocol.md#handshake`).
//!
//! Each connection counts the `INPUT_KEY` and `INPUT_PASTE` frames its read
//! loop takes, under a token it hands the client. A client that redials after
//! a drop names that token in its next `HELLO` and learns exactly how many
//! arrived, so it resends only the rest. Reading the count fences the old
//! connection: a frame of that link still in flight is dropped unread, never
//! written after the count was given. One server process keeps the tokens, so
//! a restarted server knows none of them.

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_resume_reads_the_count_once_and_fences_the_old_connection() -> Result<(), String> {
        let streams = TypedStreams::default();
        let old = TypedStream::default();
        let token = streams.open(&old).ok_or("no token")?;
        drop(take(&old).await.ok_or("fenced too soon")?);
        drop(take(&old).await.ok_or("fenced too soon")?);

        assert_eq!(streams.resume(token).await, Some(2));
        assert!(
            take(&old).await.is_none(),
            "a straggler after the count lands"
        );
        assert_eq!(streams.resume(token).await, None, "a count is read once");
        assert_eq!(streams.resume([7; 16]).await, None);
        Ok(())
    }
}
