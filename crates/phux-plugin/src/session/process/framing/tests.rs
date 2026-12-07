use super::*;
use crate::wire::HostMessage;

fn reply(text: String) -> HostMessage {
    HostMessage::Reply(EffectReply {
        id: 1,
        result: EffectResult::Success {
            value: EffectValue::Input { text },
        },
    })
}

#[tokio::test]
async fn oversized_host_reply_writes_no_bytes() {
    let mut delivered = Vec::new();
    let error = write_message(&mut delivered, &reply("x".repeat(MAX_FRAME_BYTES)))
        .await
        .expect_err("framing overhead exceeds the frame cap");
    assert!(error.contains("host reply exceeds frame limit"), "{error}");
    assert!(delivered.is_empty(), "even a partial reply must not escape");
}

#[tokio::test]
async fn bounded_host_reply_writes_the_complete_json_line() {
    let message = reply("bounded".into());
    let mut expected = serde_json::to_vec(&message).expect("control frame");
    expected.push(b'\n');
    let mut delivered = Vec::new();
    write_message(&mut delivered, &message)
        .await
        .expect("bounded reply");
    assert_eq!(delivered, expected);
}
