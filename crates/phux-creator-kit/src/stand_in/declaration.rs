//! What the service tells phux it is.

use serde_json::{Value, json};

use super::{NAME, TELL};

pub(super) fn declaration() -> Value {
    let observe = json!({"verbs": ["observe"]});
    let read = |name: &str| {
        json!({
            "name": name, "effect": "read", "need": observe,
            "repeat": "safe", "timeout_ms": 5000,
        })
    };
    json!({
        "name": NAME,
        "version": "2026.12",
        "contract": 1,
        "flavors": [{
            "name": "conversation",
            "title": "Campfire conversation",
            "opens": false,
            "options_format": "acme.none/1",
            "outputs": [
                {
                    "name": "events", "delivery": "log",
                    "formats": ["acme.event/1"], "watch": observe,
                },
                {
                    "name": "now", "delivery": "snapshot",
                    "formats": ["acme.now/1"], "watch": observe,
                },
            ],
            "methods": [
                read("members"),
                {
                    "name": TELL, "effect": "write",
                    "need": {"verbs": ["input"]}, "repeat": "once", "timeout_ms": 5000,
                },
            ],
            "events": [{"name": "mentioned", "need": observe}],
            "facts": {
                "placeable": true,
                "needs_binding": false,
                "can_be_bound_to": false,
                "can_run_again": false,
                "controllable": false,
                "ends_with": "itself",
                "holds_server": false,
                "converses": true,
            },
            // Something this phux has never heard of.
            "mood": "warm",
        }],
        "methods": [read("conversations")],
    })
}
