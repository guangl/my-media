// swift-tools-version: 6.0
import PackageDescription

let package = Package(
  name: "MyMedia",
  platforms: [.macOS("27.2"), .iOS("27.2")],
  targets: [
    .target(name: "MyMediaKit"),
    .executableTarget(name: "MyMedia", dependencies: ["MyMediaKit"]),
    .testTarget(name: "MyMediaKitTests", dependencies: ["MyMediaKit"]),
  ])
