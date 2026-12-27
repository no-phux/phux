#[test]
fn another_uid_on_the_owner_socket_is_not_the_owner() {
    let mut stranger = peer(TransportType::UnixSocket);
    stranger.uid = stranger.uid.wrapping_add(1);
    assert!(ScopedPolicy::local().decide(&stranger, None).is_err());
    let (_dir, path, _id) = enrolled(&["*@global"]);
    assert!(paired_policy(&path).decide(&stranger, None).is_err());
}

#[test]
fn a_full_64_grant_ceiling_loads_and_admits_as_one_clause_per_grant() {
    let mut scopes = vec!["*@global".to_owned()];
    scopes.extend((0..63).map(|n| format!("observe@host:h{n}")));
    assert!(crate::workload::validate_scopes(&scopes).is_ok());
    let ceiling = TerminalScopeSet::parse_all(&scopes).unwrap();
    let grant = ConnectionGrant::scoped(ceiling, None).unwrap();
    let Authority::Scoped { effective, .. } = &grant.authority else {
        panic!("a scoped grant");
    };
    assert_eq!(effective.clauses().len(), 64);
    scopes.push("observe@host:h63".to_owned());
    assert!(
        crate::workload::validate_scopes(&scopes).is_err(),
        "65 selectors exceed the set"
    );
}

#[test]
fn persisted_ceilings_refuse_ids_that_restart_with_the_server() {
    use crate::workload::{WorkloadError, validate_scopes};
    for scope in [
        "observe@group:1",
        "observe@terminal:3",
        "observe@terminal:h/3",
    ] {
        let scopes = ["inventory@global".to_owned(), scope.to_owned()];
        assert!(
            matches!(
                validate_scopes(&scopes),
                Err(WorkloadError::UnstableSelector { index: 2 })
            ),
            "{scope}"
        );
    }
    let session = phux_protocol::ids::SessionKey::new([0x11; 16]).unwrap();
    let resource = phux_protocol::ids::ResourceKey::new([0x22; 16]).unwrap();
    for scope in [
        "*@global".to_owned(),
        "observe@host".to_owned(),
        "observe@host:devbox".to_owned(),
        format!("observe,input@session:{session}"),
        format!("*@resource:{resource}"),
    ] {
        assert!(
            validate_scopes(std::slice::from_ref(&scope)).is_ok(),
            "{scope}"
        );
    }
    // A record key outlives the process, so a registry may hold one.
    let key = [8_u8; 4];
    let keyed = serde_json::json!({
        "version": 1,
        "credentials": [{
            "id": crate::workload::credential_id(&key),
            "public_key": hex::encode(key),
            "scopes": [format!("observe@session:{session}"), format!("input@resource:{resource}")],
            "expires_at": null,
            "revoked_at": null,
        }],
    });
    assert!(WorkloadRegistry::from_bytes(keyed.to_string().as_bytes()).is_ok());
    // A registry file holding one is malformed: the whole snapshot is.
    let key = [7_u8; 4];
    let file = serde_json::json!({
        "version": 1,
        "credentials": [{
            "id": crate::workload::credential_id(&key),
            "public_key": hex::encode(key),
            "scopes": ["observe@terminal:3"],
            "expires_at": null,
            "revoked_at": null,
        }],
    });
    assert!(WorkloadRegistry::from_bytes(file.to_string().as_bytes()).is_err());
}
