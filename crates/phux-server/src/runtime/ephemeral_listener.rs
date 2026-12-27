//! On-demand listeners: `OPEN_LISTENER` (`docs/remote.md#attaching-over-ssh`, ADR-0120).
//!
//! `phux attach --ssh HOST` asks the far server for a one-attach QUIC door
//! that admits only a token minted for it. It closes once its linger passes
//! with no connection open through it. It is deliberately not a
//! `RuntimeFlags` entry, so an upgrade drops it rather than re-opening it.

#[cfg(test)]
mod tests {
    use super::*;

    fn request(transport: ListenerTransport, port_range: Option<(u16, u16)>) -> OpenRequest {
        OpenRequest {
            transport,
            port_range,
            linger_secs: 0,
        }
    }

    #[test]
    fn linger_defaults_and_clamps() {
        assert_eq!(effective_linger(0), DEFAULT_LINGER);
        assert_eq!(effective_linger(5), Duration::from_secs(5));
        assert_eq!(effective_linger(u32::MAX), MAX_LINGER);
    }

    #[test]
    fn only_quic_and_well_formed_ranges_validate() {
        assert!(validate(&request(ListenerTransport::Quic, None)).is_ok());
        assert!(validate(&request(ListenerTransport::Quic, Some((60000, 61000)))).is_ok());
        assert!(validate(&request(ListenerTransport::Quic, Some((7, 7)))).is_ok());

        let unknown = validate(&request(ListenerTransport::Unknown(3), None)).unwrap_err();
        assert!(unknown.contains("transport 3"), "{unknown}");
        let inverted = validate(&request(ListenerTransport::Quic, Some((9, 3)))).unwrap_err();
        assert!(inverted.contains("9-3"), "{inverted}");
        assert!(validate(&request(ListenerTransport::Quic, Some((0, 5)))).is_err());
    }

    #[test]
    fn a_range_binds_inside_it_and_reports_exhaustion() {
        let tried = std::cell::RefCell::new(Vec::new());
        let bound = bind_listener(Some((40000, 40009)), |addr| {
            tried.borrow_mut().push(addr.port());
            Ok(addr.port())
        })
        .expect("the first port binds");
        assert!((40000..=40009).contains(&bound));

        let exhausted = bind_listener::<u16>(Some((40000, 40003)), |_| {
            Err(QuicBindError::Io(io::Error::from(io::ErrorKind::AddrInUse)))
        })
        .unwrap_err();
        assert!(matches!(
            exhausted,
            BindFailure::RangeExhausted {
                min: 40000,
                max: 40003
            }
        ));
    }

    #[test]
    fn ipv6_failure_falls_back_to_ipv4() {
        let bound = bind_listener(None, |addr| {
            if addr.is_ipv6() {
                Err(QuicBindError::Io(io::Error::from(
                    io::ErrorKind::AddrNotAvailable,
                )))
            } else {
                Ok(addr)
            }
        })
        .expect("ipv4 fallback");
        assert_eq!(bound, SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)));
    }

    #[tokio::test(start_paused = true)]
    async fn a_live_connection_holds_it_open_and_the_clock_restarts_on_leave() {
        let (tx, rx) = watch::channel(0usize);
        let token = CancellationToken::new();
        let started = tokio::time::Instant::now();
        let driver = async {
            tokio::time::sleep(Duration::from_secs(20)).await;
            tx.send_modify(|count| *count += 1);
            // Held far past the linger: an attached client never times out.
            tokio::time::sleep(Duration::from_secs(300)).await;
            tx.send_modify(|count| *count -= 1);
        };
        let (reason, ()) =
            tokio::join!(close_when_idle(rx, Duration::from_secs(30), &token), driver);
        assert_eq!(reason, CloseReason::Idle);
        // 20s idle + 300s attached + a full 30s linger after the last leave.
        assert_eq!(started.elapsed(), Duration::from_secs(350));
    }

    #[tokio::test(start_paused = true)]
    async fn cancellation_closes_it_immediately() {
        let (_tx, rx) = watch::channel(1usize);
        let token = CancellationToken::new();
        token.cancel();
        let reason = close_when_idle(rx, Duration::from_secs(30), &token).await;
        assert_eq!(reason, CloseReason::Cancelled);
    }
}
