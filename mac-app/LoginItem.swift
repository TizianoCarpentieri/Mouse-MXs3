import Foundation

enum LoginAgent {
    static let label = "local.mxcontrol.mac"

    static func plistURL(homeDirectory: URL = FileManager.default.homeDirectoryForCurrentUser) -> URL {
        homeDirectory
            .appendingPathComponent("Library", isDirectory: true)
            .appendingPathComponent("LaunchAgents", isDirectory: true)
            .appendingPathComponent("\(label).plist")
    }

    static func isTranslocated(bundlePath: String) -> Bool {
        bundlePath.contains("/AppTranslocation/")
    }

    static func targetExecutablePath(
        bundle: Bundle = .main,
        fileManager: FileManager = .default,
        homeDirectory: URL = FileManager.default.homeDirectoryForCurrentUser
    ) -> String? {
        if isTranslocated(bundlePath: bundle.bundlePath) {
            let installed = homeDirectory
                .appendingPathComponent("Applications", isDirectory: true)
                .appendingPathComponent("MX Control.app", isDirectory: true)
                .appendingPathComponent("Contents/MacOS/MXControl")
                .path
            return fileManager.isExecutableFile(atPath: installed) ? installed : nil
        }
        return bundle.executablePath
    }

    static func plistData(executablePath: String) throws -> Data {
        let dictionary: [String: Any] = [
            "Label": label,
            "ProgramArguments": [executablePath, "--background"],
            "RunAtLoad": true,
            "LimitLoadToSessionType": "Aqua",
            "ProcessType": "Interactive",
            "AssociatedBundleIdentifiers": [label]
        ]
        return try PropertyListSerialization.data(fromPropertyList: dictionary, format: .xml, options: 0)
    }

    static func sync(
        enabled: Bool,
        bundle: Bundle = .main,
        fileManager: FileManager = .default,
        homeDirectory: URL = FileManager.default.homeDirectoryForCurrentUser
    ) throws {
        let url = plistURL(homeDirectory: homeDirectory)
        if !enabled {
            if fileManager.fileExists(atPath: url.path) {
                try fileManager.removeItem(at: url)
            }
            return
        }
        guard let executablePath = targetExecutablePath(
            bundle: bundle,
            fileManager: fileManager,
            homeDirectory: homeDirectory
        ) else {
            throw ControlError(
                message: "Sposta MX Control.app in ~/Applications per attivare l’avvio automatico all’accesso."
            )
        }
        let data = try plistData(executablePath: executablePath)
        if let existing = try? Data(contentsOf: url), existing == data {
            return
        }
        try fileManager.createDirectory(
            at: url.deletingLastPathComponent(),
            withIntermediateDirectories: true
        )
        try data.write(to: url, options: .atomic)
    }
}
