use super::*;

fn parse(name: &str, args: &Value) -> Result<Operation, ToolError> {
    Operation::parse(name, args, &mut |explicit| {
        explicit.unwrap_or("nobody").to_owned()
    })
}

#[test]
fn mail_send_takes_the_text_as_given_and_refuses_the_doorbell_fields() {
    let Operation::Send(send) = parse(
        "phux_mail_send",
        &json!({"to": ["-x"], "thread": "t", "message": "--help", "as": "pi@749"}),
    )
    .unwrap() else {
        unreachable!("a send");
    };
    assert_eq!(
        (send.to, send.body, send.from),
        (
            vec!["-x".to_owned()],
            "--help".to_owned(),
            "pi@749".to_owned()
        )
    );
    for field in ["ring", "socket"] {
        let mut args = json!({"to": ["@7"], "thread": "t", "message": "m"});
        args[field] = json!(false);
        assert!(parse("phux_mail_send", &args).is_err(), "{field}");
    }
}

#[test]
fn claims_refuse_relative_paths_and_unknown_fields_and_normalize_the_rest() {
    assert!(parse("phux_claim_take", &json!({"paths": ["rel"]})).is_err());
    assert!(parse("phux_claim_take", &json!({"paths": ["/a"], "bogus": 1})).is_err());
    let Operation::Take(take) = parse(
        "phux_claim_take",
        &json!({"paths": ["/a/./b/../c"], "shared": true, "ttl_secs": 60, "as": "pi@749"}),
    )
    .unwrap() else {
        unreachable!("a take");
    };
    assert_eq!(take.paths, ["/a/c"]);
    assert!(!take.exclusive);
    assert_eq!((take.ttl_secs, take.holder.as_str()), (60, "pi@749"));
}

#[test]
fn lease_mutations_require_the_exact_receipt_and_reject_unsafe_forms() {
    for tool in ["phux_claim_renew", "phux_claim_release"] {
        for bad in [
            json!({}),
            json!({"fence": 0}),
            json!({"fence": -1}),
            json!({"fence": "1"}),
            json!({"fence": 1.5}),
            json!({"fence": u64::MAX}),
            json!({"paths": ["/a"]}),
            json!({"fence": 1, "paths": []}),
        ] {
            assert!(parse(tool, &bad).is_err(), "{tool}: {bad}");
        }
    }
    let Operation::Renew(renew) =
        parse("phux_claim_renew", &json!({"fence": 12, "as": "@749"})).unwrap()
    else {
        unreachable!("a renewal");
    };
    assert_eq!((renew.fence, renew.ttl_secs), (12, DEFAULT_CLAIM_SECS));
    assert!(parse("phux_claim_release", &json!({"fence": 12, "ttl_secs": 60})).is_err());
}

/// What the schema refuses never reaches the store, and the message names
/// the argument.
#[test]
fn arguments_outside_the_schema_are_refused_by_name() {
    let long_note = "n".repeat(513);
    for (tool, args, named) in [
        (
            "phux_claim_take",
            json!({"paths": ["/a"], "ttl_secs": 0}),
            "ttl_secs",
        ),
        (
            "phux_claim_take",
            json!({"paths": ["/a"], "ttl_secs": 86401}),
            "ttl_secs",
        ),
        (
            "phux_claim_take",
            json!({"paths": ["/a"], "note": long_note}),
            "note",
        ),
        (
            "phux_claim_renew",
            json!({"fence": 1, "ttl_secs": 0}),
            "ttl_secs",
        ),
        (
            "phux_mail_send",
            json!({"to": [], "thread": "t", "message": "m"}),
            "to",
        ),
        ("phux_mail_read", json!({"thread": null}), "thread"),
        ("phux_mail_read", json!({"all": null}), "all"),
    ] {
        let err = parse(tool, &args).expect_err(tool).to_string();
        assert!(err.contains(&format!("`{named}`")), "{tool} {args}: {err}");
    }
}

#[test]
fn store_failures_carry_the_cli_error_document() {
    let usage = failure(&phux_work::Error::InvalidText {
        field: "address".into(),
        reason: "bad".into(),
    })
    .document();
    assert_eq!(
        (usage["error"]["code"].as_str(), usage["exit_code"].as_u64()),
        (Some("usage_error"), Some(2))
    );
}

#[test]
fn mail_durable_identity_is_independent_of_adapter_identity() {
    let key = "12345678123456781234567812345678";
    let Operation::Send(request) = parse(
        "phux_mail_send",
        &json!({"to":["b"], "thread":"t", "message":"m", "operation_id":key}),
    )
    .unwrap() else {
        unreachable!("mail");
    };
    assert_eq!(request.operation_id.to_hex(), key);
    for bad in ["", "bad", "00000000000000000000000000000000"] {
        assert!(
            parse(
                "phux_mail_send",
                &json!({"to":["b"], "thread":"t", "message":"m", "operation_id":bad})
            )
            .is_err()
        );
    }
}

#[test]
fn every_spec_is_parsed() {
    for spec in SPECS {
        let name = spec.name;
        assert!(
            !matches!(parse(name, &json!({})), Err(err) if err.to_string().contains("unknown coordination tool")),
            "{name}"
        );
    }
}
