//! Input for a block that the sender does not watch.

use phux_protocol::v2 as wire;
use phux_protocol::v2::client as ask;
use phux_protocol::v2::server::{Failed, Failure};
use phux_protocol::wire::frame::ErrorCode;

use super::link::{Link, LinkError};

/// Input for a block that the sender does not watch.
#[derive(Debug, Clone)]
pub struct Sending {
    /// Names it. Sent again with the same one, nothing goes in twice.
    pub operation: wire::OperationId,
    /// The block.
    pub block: wire::BlockRef,
    /// Who or what typed it.
    pub act: ask::Act,
    /// The input, in a format the block takes.
    pub input: wire::Opaque,
    /// Only if nobody typed there for this long.
    pub quiet_ms: Option<u32>,
    /// Only while the program of this name reads there.
    pub for_reader: Option<String>,
}

impl Link {
    /// Whether the server lets input for a named reader go to that one alone.
    #[must_use]
    pub fn looks_who_reads(&self) -> bool {
        self.has(wire::FOR_READER)
    }

    /// Whether a terminal here takes a question about a link.
    #[must_use]
    pub fn asks_about_links(&self) -> bool {
        self.has(wire::OPEN_LINK)
    }

    /// Put input into a block, and wait until it is there.
    ///
    /// # Errors
    ///
    /// [`LinkError`]. `not_supported`, and nothing is sent, when it is for a
    /// named reader and the server would type it for any.
    pub async fn send_input(&mut self, sending: &Sending) -> Result<(), LinkError> {
        if sending.for_reader.is_some() && !self.looks_who_reads() {
            return Err(too_old(self.version()));
        }
        let request_id = self.number();
        let input = ask::SendInput {
            request_id,
            caller: None,
            operation: sending.operation,
            block: sending.block,
            act: sending.act,
            input: sending.input.clone(),
            quiet_ms: sending.quiet_ms,
            for_reader: sending.for_reader.clone(),
            asked_by: None,
        };
        self.send(input).await?;
        self.finished(request_id).await
    }
}

fn too_old(server: &str) -> LinkError {
    let refusal = wire::Refusal {
        reason: "not_supported".to_owned(),
        why: Vec::new(),
        blocks: Vec::new(),
        tabs: Vec::new(),
        held_by: None,
        again_in_ms: None,
        extra: wire::Extra::new(),
    };
    let message = format!(
        "nothing was sent: the server runs an older phux ({server}), which can't keep input for \
         one program from another; `phux upgrade` takes it along"
    );
    LinkError::Refused(Box::new(Failed {
        request_id: None,
        code: ErrorCode::Unsupported,
        message,
        refusal: Some(Box::new(refusal)),
        outcome: Some(Failure::Refused),
        operation: None,
    }))
}

#[cfg(test)]
mod tests {
    use bytes::BytesMut;
    use phux_protocol::v2::server::HelloOk;
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    use tokio::net::UnixListener;

    use super::*;

    type Broke = Box<dyn std::error::Error + Send + Sync>;

    /// What a server with these features is sent after the greeting, when the
    /// input is for `reader`, and what the sender is told.
    async fn sent(
        features: Option<Vec<String>>,
        reader: Option<&str>,
    ) -> Result<(usize, LinkError), Broke> {
        let home = tempfile::tempdir()?;
        let socket = home.path().join("s");
        let listens = UnixListener::bind(&socket)?;
        let server = tokio::spawn(async move {
            let (mut client, _) = listens.accept().await?;
            assert_ne!(client.read(&mut [0; 4096]).await?, 0);
            let welcome = HelloOk {
                major: 2,
                minor: 0,
                patch: 0,
                server: wire::InstanceId::from_bytes([1; 16]),
                max_chunk_bytes: 65536,
                compression: None,
                typed_stream: None,
                typed_resumed: None,
                host: wire::HostKey::from_bytes([2; 16]),
                client: 1,
                you: None,
                features,
                within: None,
                program: "phux 0.1.0".to_owned(),
            };
            let mut out = BytesMut::new();
            let written = wire::ToClient::from(welcome).encode(&mut out);
            written.map_err(|why| why.to_string())?;
            client.write_all(&out).await?;
            Ok::<_, Broke>(client.read(&mut [0; 4096]).await?)
        });
        let mut link = Link::connect(&socket, "test").await?;
        let sending = Sending {
            operation: wire::OperationId::from_bytes([3; 16]),
            block: wire::BlockRef {
                host: wire::HostKey::from_bytes([2; 16]),
                block: wire::BlockKey::from_bytes([4; 16]),
            },
            act: ask::Act::Program,
            input: wire::Opaque::new("typed", b"rm -r .\r".to_vec()),
            quiet_ms: None,
            for_reader: reader.map(str::to_owned),
        };
        let why = link.send_input(&sending).await.err().ok_or("it was sent")?;
        drop(link);
        Ok((server.await??, why))
    }

    /// Such a server passes over the reader and types, so a shell would run
    /// what is meant for an agent.
    #[tokio::test]
    async fn a_server_that_cannot_look_who_reads_is_sent_nothing() -> Result<(), Broke> {
        let (bytes, why) = sent(None, Some("claude")).await?;
        assert_eq!(bytes, 0);
        let LinkError::Refused(why) = why else {
            panic!("{why}")
        };
        assert_eq!(
            why.refusal.map(|no| no.reason.clone()).as_deref(),
            Some("not_supported")
        );
        assert_eq!(why.outcome, Some(Failure::Refused));
        assert!(why.message.contains("0.1.0"), "{}", why.message);

        let knows = Some(vec![wire::FOR_READER.to_owned()]);
        assert_ne!(sent(knows, Some("claude")).await?.0, 0);
        assert_ne!(sent(None, None).await?.0, 0);
        Ok(())
    }
}
