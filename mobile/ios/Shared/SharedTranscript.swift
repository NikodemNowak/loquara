import Foundation

/// The last transcript, shared with the keyboard through the App Group.
struct SharedTranscript: Codable, Equatable {
    var id: UUID
    var text: String
    var date: Date

    private static let key = "lastTranscript"

    static func load() -> SharedTranscript? {
        guard let data = AppGroup.defaults?.data(forKey: key) else { return nil }
        return try? JSONDecoder().decode(SharedTranscript.self, from: data)
    }

    func save() {
        guard let data = try? JSONEncoder().encode(self) else { return }
        AppGroup.defaults?.set(data, forKey: Self.key)
    }
}

/// Sideloading tools may rename the App Group to one the signing team owns, so the name is
/// read from the provisioning profile the app was actually signed with.
enum AppGroup {
    static let declared = "group.pl.nikodemnowak.loquara"

    static let defaults: UserDefaults? = {
        let candidates = profileGroups() + [declared]
        let group = candidates.first {
            FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: $0) != nil
        }
        return group.flatMap { UserDefaults(suiteName: $0) }
    }()

    private static func profileGroups() -> [String] {
        guard let url = Bundle.main.url(forResource: "embedded", withExtension: "mobileprovision"),
            let data = try? Data(contentsOf: url)
        else { return [] }
        return groups(inProfile: data)
    }

    /// A profile is a signed envelope around an XML property list.
    static func groups(inProfile data: Data) -> [String] {
        guard let start = data.range(of: Data("<?xml".utf8)),
            let end = data.range(of: Data("</plist>".utf8), in: start.lowerBound..<data.endIndex),
            let plist = try? PropertyListSerialization.propertyList(
                from: data.subdata(in: start.lowerBound..<end.upperBound), format: nil) as? [String: Any],
            let entitlements = plist["Entitlements"] as? [String: Any]
        else { return [] }
        return entitlements["com.apple.security.application-groups"] as? [String] ?? []
    }
}
