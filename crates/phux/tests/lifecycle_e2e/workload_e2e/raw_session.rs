/// One raw QUIC connection to the far listener, dialed the way the registry
/// entry says (its token, pin, and enrolled certificate), with HELLO sent.
struct RawSession {
    runtime: tokio::runtime::Runtime,
    connection: phux_dial::quic::QuicConnection,
}

impl RawSession {
    fn open(entry: &toml::Value, port: u16) -> Self {
        let token = std::fs::read_to_string(entry_path(entry, "token-file")).expect("token");
        let dial = phux_dial::quic::QuicDial {
            addr: std::net::SocketAddr::from(([127, 0, 0, 1], port)),
            alternates: Vec::new(),
            server_name: "localhost".to_owned(),
            token: Some(phux_dial::quic::parse_token_hex(token.trim()).expect("hex token")),
            trust: phux_dial::CertTrust::Pinned(
                entry["cert-fingerprint"].as_str().expect("pin").to_owned(),
            ),
            identity: Some(phux_dial::TlsClientIdentity::PemFiles {
                certificate: entry_path(entry, "client-cert"),
                private_key: entry_path(entry, "client-key"),
            }),
            inner: None,
        };
        Self::dial_with_hello(&dial)
    }

    fn next_packet(&mut self) -> Option<Vec<u8>> {
        let recv = &mut self.connection.3;
        self.runtime.block_on(async {
            let mut header = [0_u8; 4];
            let read = tokio::time::timeout(READY_DEADLINE, recv.read_exact(&mut header)).await;
            let Ok(Ok(())) = read else { return None };
            let len = u32::from_be_bytes(header) as usize;
            let mut packet = header.to_vec();
            packet.resize(4 + len, 0);
            recv.read_exact(&mut packet[4..]).await.ok()?;
            Some(packet)
        })
    }

    fn next_message(&mut self) -> Option<ToClient> {
        match FromServer::decode(&self.next_packet()?.into()).expect("decode a message") {
            FromServer::Client(message) => Some(message),
            FromServer::Creator(message) => panic!("that is for creators: {message:?}"),
        }
    }

    fn await_welcome(&mut self) {
        let first = self.next_message();
        assert!(matches!(first, Some(ToClient::HelloOk(_))), "{first:?}");
    }

    /// Every message until the server closes.
    fn messages_until_close(&mut self) -> Vec<ToClient> {
        std::iter::from_fn(|| self.next_message()).collect()
    }

    /// How the connection ended, once it has. The stream can end before it.
    fn close_reason(&self) -> String {
        let closed = self.connection.1.closed();
        let reason = self
            .runtime
            .block_on(async { tokio::time::timeout(READY_DEADLINE, closed).await });
        format!("{reason:?}")
    }

    /// Dial `dial` and send HELLO. A refused connection may already be
    /// closing, so the write is not checked; the following reads and the
    /// close reason establish the refusal.
    fn dial_with_hello(dial: &phux_dial::quic::QuicDial) -> Self {
        let runtime = crate::common::runtime();
        let mut connection = runtime
            .block_on(phux_dial::quic::dial(dial))
            .expect("the TLS handshake completes on the client side");
        let mut encoded = bytes::BytesMut::new();
        let hello = FromClient::from(Hello::new("workload-e2e"));
        hello.encode(&mut encoded).expect("encode");
        let _ = runtime.block_on(connection.2.write_all(&encoded));
        Self {
            runtime,
            connection,
        }
    }
}
