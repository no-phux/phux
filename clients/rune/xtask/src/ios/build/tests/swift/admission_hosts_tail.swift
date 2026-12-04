
}
let defaults = HostSettings.defaults
let old = ["endpoint": "quic://old", "certificate_pin": "old-pin"]
let next = ["endpoint": "quic://next", "certificate_pin": "next-pin", "name": "Next"]
defaults.set(old, forKey: "remote-host")
defaults.set("Old", forKey: HostSettings.nameKey)
defaults.set([next], forKey: HostSettings.computersKey)
do {
    _ = try HostSettings.select("quic://next")
    preconditionFailure("Keychain failure must propagate")
} catch {}
precondition(defaults.dictionary(forKey: "remote-host") as? [String: String] == old,
             "failure must not select another host")
precondition(defaults.string(forKey: HostSettings.nameKey) == "Old")
keychainStatus = errSecSuccess
credential = Data([0xff])
do { _ = try HostSettings.select("quic://next"); preconditionFailure("invalid UTF-8") } catch {}
precondition(defaults.dictionary(forKey: "remote-host") as? [String: String] == old)
precondition(defaults.string(forKey: HostSettings.nameKey) == "Old")
credential = Data("selected-token".utf8)
let selected = try HostSettings.select("quic://next")
precondition(selected?["token"] as? String == "selected-token")
precondition(selected?["name"] == nil, "display name is not a config field")
precondition(defaults.dictionary(forKey: "remote-host")?["token"] == nil)
precondition(defaults.dictionary(forKey: "remote-host")?["endpoint"] as? String == "quic://next")
precondition(defaults.string(forKey: HostSettings.nameKey) == "Next")
let reloaded = try HostSettings.load()
precondition(reloaded?["token"] as? String == "selected-token")
let before = defaults.dictionary(forKey: "remote-host") as? [String: String]
let missing = try HostSettings.select("quic://missing")
precondition(missing == nil)
precondition(defaults.dictionary(forKey: "remote-host") as? [String: String] == before)
