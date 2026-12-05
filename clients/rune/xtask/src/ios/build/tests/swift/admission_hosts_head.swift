
import Foundation
import CoreFoundation

enum NativeFailure: Error { case message(String) }
let kSecClass = "class", kSecClassGenericPassword = "password"
let kSecAttrService = "service", kSecAttrAccount = "account"
let kSecReturnData = "data", kSecMatchLimit = "limit", kSecMatchLimitOne = "one"
let errSecSuccess: Int32 = 0, errSecItemNotFound: Int32 = -25300
var keychainStatus: Int32 = -25308
var credential = Data("selected-token".utf8)
@MainActor func SecItemCopyMatching(_ query: CFDictionary,
                                    _ result: UnsafeMutablePointer<CFTypeRef?>) -> Int32 {
    result.pointee = credential as CFData
    return keychainStatus
}
@MainActor final class MemoryDefaults {
    var values: [String: Any] = [:]
    func set(_ value: Any, forKey key: String) { values[key] = value }
    func removeObject(forKey key: String) { values.removeValue(forKey: key) }
    func dictionary(forKey key: String) -> [String: Any]? { values[key] as? [String: Any] }
    func array(forKey key: String) -> [Any]? { values[key] as? [Any] }
    func string(forKey key: String) -> String? { values[key] as? String }
}
@MainActor enum HostSettings {
    static let service = "test"
    static let nameKey = "paired-computer-name"
    static let computersKey = "paired-computers"
    static let defaults = MemoryDefaults()
