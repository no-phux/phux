//! Who a connection is to the server it reaches (ADR-0106): one
//! `GET_METADATA` of the read-only `phux.whoami/v1` Global key, which the
//! server answers from the connection's own identity.
//!
//! Shared by `phux whoami` and the `phux_whoami` MCP tool. Each surface
//! dials, then prints the record or the refusal on its own channel.

use schemars::JsonSchema;
use serde::Deserialize;

/// `phux_whoami`: who this connection is to one server.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WhoamiRequest {
    /// Override the UDS path of the server to diagnose. Defaults to `PHUX_SOCKET` or the daemon
    /// default.
    pub socket: Option<String>,
}

#[cfg(test)]
mod tests {

    use phux_protocol::caps::{ServerFeature, ServerFeatureSet};
    use phux_protocol::wire::frame::{Scope, WHOAMI_KEY};

    use super::{Fetched, WhoamiError, fetch_on, parse};
    use crate::attach::connection::Connection;
    use crate::contract::codes;
    use crate::testkit::{ScriptSpec, ScriptedServer, bearer_whoami};

    /// Serve `spec` on one end of a socket pair and run the verb's exchange
    /// on the other.
    async fn exchange(spec: ScriptSpec) -> Result<Fetched, WhoamiError> {
        let (client, server) = tokio::net::UnixStream::pair().unwrap();
        let server_task = tokio::spawn(ScriptedServer::on_stream(server, spec).run());
        let mut conn = Connection::from_stream(client);
        let result = fetch_on(&mut conn).await;
        drop(conn);
        let _ = server_task.await;
        result
    }

    /// `--json` prints the server's object as sent, additive fields and all.
    #[test]
    fn json_passes_the_record_through_verbatim() {
        let mut raw = serde_json::to_value(bearer_whoami()).unwrap();
        raw["later"] = serde_json::json!(true);
        let fetched = parse(raw.to_string().as_bytes()).expect("a record parses");
        assert_eq!(fetched.raw, raw);
        assert_eq!(fetched.record, bearer_whoami());
    }

    #[test]
    fn a_value_that_is_not_a_record_is_refused() {
        for bytes in [&b"not json"[..], br#"{"schema_version":1}"#] {
            assert!(matches!(parse(bytes), Err(WhoamiError::BadAnswer(_))));
        }
    }

    /// A server without the feature bit is refused before any read.
    #[tokio::test]
    async fn an_older_server_is_refused_with_server_too_old() {
        let result = exchange(ScriptSpec::new().server_features(ServerFeatureSet::new())).await;
        let err = result.expect_err("no WHOAMI bit");
        assert!(matches!(err, WhoamiError::Unsupported), "{err:?}");
        let contract = err.refusal();
        assert_eq!(contract.code, codes::SERVER_TOO_OLD);
        assert!(contract.message.contains("predates `phux whoami`"));
    }

    /// A current server's record comes back typed and raw.
    #[tokio::test]
    async fn a_current_server_answers_with_the_record() {
        let bytes = serde_json::to_vec(&bearer_whoami()).unwrap();
        let spec = ScriptSpec::new()
            .server_features(ServerFeatureSet::with(&[ServerFeature::Whoami]))
            .stored_metadata(Scope::Global, WHOAMI_KEY, bytes);
        let fetched = exchange(spec).await.expect("the record is read");
        assert_eq!(fetched.record, bearer_whoami());
    }

    /// An advertised feature with no value is a broken answer, not "nobody".
    #[tokio::test]
    async fn an_absent_value_is_a_bad_answer() {
        let spec =
            ScriptSpec::new().server_features(ServerFeatureSet::with(&[ServerFeature::Whoami]));
        let err = exchange(spec).await.expect_err("no value");
        assert!(matches!(err, WhoamiError::BadAnswer(_)), "{err:?}");
        assert_eq!(err.refusal().code, codes::TRANSPORT);
    }
}
