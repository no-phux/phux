/// Shipped `RuneAccessibilityTree.swift`, run against inert reader types.
///
/// A visible live region is a stop and is announced; only Rune's synthetic
/// one-point announcer under the window is withheld from the reading order.

let launch = readerReading([
    readerNode(
        "dialog",
        key: "phone-navigation-layer-modal",
        name: "Sessions",
        states: ["modal"],
        bounds: [0.0, 0.0, 393.0, 852.0],
        children: [
            readerNode(
                "scroll-view",
                key: "phone-session-list",
                states: ["clips"],
                actions: ["scroll-up", "scroll-down"],
                bounds: [0.0, 142.0, 393.0, 630.0],
                children: [
                    readerNode(
                        "status",
                        key: "opencode-launch-status",
                        name: "mac · budget · /…/work",
                        description: "mac · budget · /home/developer/workspaces/example/work",
                        states: ["live-polite"],
                        bounds: [16.0, 300.0, 361.0, 22.0]
                    )
                ]
            )
        ]
    )
])
let launchStatus = launch.items.first { $0.key == "opencode-launch-status" }
precondition(
    launchStatus?.role == "status" && launchStatus?.label == "mac · budget · /…/work",
    "the keyed launch status is not a status stop: \(String(describing: launchStatus))"
)
precondition(
    launchStatus?.hint == "mac · budget · /home/developer/workspaces/example/work",
    "the launch status lost its full-path description: \(String(describing: launchStatus?.hint))"
)
precondition(launchStatus?.whole == true, "the fully visible launch status is not whole")
precondition(
    launch.live.contains("mac · budget · /…/work"),
    "the launch status is not announced: \(launch.live)"
)

let compose = readerReading([
    readerNode(
        "status",
        key: "opencode-compose-words",
        name: "Not sent: the connection closed.",
        states: ["live-polite"],
        bounds: [16.0, 800.0, 361.0, 20.0]
    )
])
precondition(
    compose.items.contains {
        $0.key == "opencode-compose-words"
            && $0.role == "status"
            && $0.label == "Not sent: the connection closed."
    },
    "the compose warning is not a status stop"
)
precondition(compose.live.contains("Not sent: the connection closed."), "the compose warning is not announced")

let alert = readerReading([
    readerNode(
        "alert",
        key: "changes-error",
        name: "Couldn’t read checkout",
        states: ["live-assertive"],
        bounds: [16.0, 430.0, 361.0, 20.0]
    )
])
precondition(
    alert.items.contains {
        $0.key == "changes-error" && $0.role == "alert" && $0.label == "Couldn’t read checkout"
    },
    "the assertive alert is not an alert stop"
)
precondition(alert.live.contains("Couldn’t read checkout"), "the assertive alert is not announced")

// A status container with no action inside is one stop: its text is the
// stop, not one more stop per label it draws.
let container = readerReading([
    readerNode(
        "status",
        key: "empty-inbox",
        states: ["live-polite"],
        bounds: [16.0, 460.0, 361.0, 120.0],
        children: [
            readerNode("label", name: "Nothing needs you", bounds: [16.0, 480.0, 361.0, 20.0]),
            readerNode(
                "label",
                name: "What lands here shows up here.",
                bounds: [16.0, 510.0, 361.0, 40.0]
            )
        ]
    )
])
precondition(container.items.count == 1, "the status container is \(container.items.count) stops, not one")
let empty = container.items.first
precondition(empty?.key == "empty-inbox", "the container stop lost its key: \(String(describing: empty))")
precondition(
    empty?.label.contains("Nothing needs you") == true
        && empty?.label.contains("What lands here shows up here.") == true,
    "the container did not read the words drawn inside it: \(String(describing: empty?.label))"
)

// No words and nothing inside: no empty stop is invented.
let blank = readerReading([
    readerNode(
        "status",
        key: "blank-status",
        states: ["live-polite"],
        bounds: [16.0, 600.0, 361.0, 20.0]
    )
])
precondition(blank.items.isEmpty, "a wordless status invented a stop")

// A status with a real action keeps the action beside the status itself.
let withButton = readerReading([
    readerNode(
        "status",
        key: "update-status",
        name: "Update available",
        states: ["live-polite"],
        bounds: [16.0, 620.0, 361.0, 60.0],
        children: [
            readerNode(
                "button",
                key: "update-now",
                name: "Update",
                actions: ["click", "focus"],
                bounds: [16.0, 640.0, 120.0, 44.0]
            )
        ]
    )
])
precondition(
    withButton.items.contains { $0.key == "update-status" && $0.label == "Update available" },
    "the status with a button child lost the status stop"
)
precondition(
    withButton.items.contains { $0.key == "update-now" && $0.role == "button" && $0.label == "Update" },
    "the button inside a status was pruned"
)

// A live control that is not a status is still a control.
let liveButton = readerReading([
    readerNode(
        "button",
        key: "live-refresh",
        name: "Refresh feeds",
        states: ["live-polite"],
        actions: ["click", "focus"],
        bounds: [16.0, 700.0, 140.0, 44.0]
    )
])
precondition(
    liveButton.items.contains { $0.key == "live-refresh" && $0.role == "button" },
    "a live button disappeared from the reading order"
)
precondition(liveButton.live.contains("Refresh feeds"), "a live button is not announced")

// A UIKit control stands where its keyed live node is: the native takes the
// place and the words still announce.
let native = readerReading(
    [
        readerNode(
            "status",
            key: "live-native-status",
            name: "Syncing",
            states: ["live-polite"],
            bounds: [16.0, 760.0, 140.0, 22.0]
        )
    ],
    natives: ["live-native-status"]
)
precondition(
    native.items.count == 1 && native.items[0].key == "live-native-status" && native.items[0].native,
    "a live node with a native control did not leave its place to it: \(native.items)"
)
precondition(native.live.contains("Syncing"), "a native live region is not announced")

// The exact synthetic announcer: the only live window child never stopped on.
let announcer = readerReading([
    readerNode(
        "status",
        name: "Copied",
        states: ["live-polite"],
        bounds: [0.0, 0.0, 1.0, 1.0]
    )
])
precondition(announcer.items.isEmpty, "the synthetic announcer became a stop: \(announcer.items)")
precondition(announcer.live == "Copied", "the synthetic announcer must still be announced: \(announcer.live)")

// Near misses of the announcer shape stay in the reading order.
let keyedCopy = readerReading([
    readerNode(
        "status",
        key: "keyed-copy",
        name: "Copied",
        states: ["live-polite"],
        bounds: [0.0, 0.0, 1.0, 1.0]
    )
])
precondition(keyedCopy.items.contains { $0.key == "keyed-copy" }, "a keyed one-point status disappeared")

let nestedCopy = readerReading([
    readerNode(
        "region",
        key: "nested-region",
        name: "Region",
        bounds: [0.0, 0.0, 393.0, 852.0],
        children: [
            readerNode(
                "status",
                name: "Nested copy",
                states: ["live-polite"],
                bounds: [0.0, 0.0, 1.0, 1.0]
            )
        ]
    )
])
precondition(nestedCopy.items.contains { $0.label == "Nested copy" }, "a nested one-point status disappeared")

let alertCopy = readerReading([
    readerNode(
        "alert",
        name: "Danger",
        states: ["live-assertive"],
        bounds: [0.0, 0.0, 1.0, 1.0]
    )
])
precondition(
    alertCopy.items.contains { $0.role == "alert" && $0.label == "Danger" },
    "a one-point alert disappeared"
)

let offsetCopy = readerReading([
    readerNode(
        "status",
        name: "Offset copy",
        states: ["live-polite"],
        bounds: [10.0, 10.0, 1.0, 1.0]
    )
])
precondition(offsetCopy.items.contains { $0.label == "Offset copy" }, "an offset one-point status disappeared")

let childCopy = readerReading([
    readerNode(
        "status",
        name: "Copied with detail",
        states: ["live-polite"],
        bounds: [0.0, 0.0, 1.0, 1.0],
        children: [readerNode("label", name: "detail", bounds: [0.0, 0.0, 1.0, 1.0])]
    )
])
precondition(
    childCopy.items.contains { $0.label == "Copied with detail" },
    "a one-point status with children disappeared"
)

let staticCopy = readerReading([
    readerNode("status", name: "Static", bounds: [0.0, 0.0, 1.0, 1.0])
])
precondition(staticCopy.items.contains { $0.label == "Static" }, "a one-point status without live dropped")
