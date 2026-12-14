// swift-tools-version: 6.0
import PackageDescription

let package = Package(
  name: "MyMedia",
  platforms: [.macOS("27.2"), .iOS("27.2")],
  products: [.library(name: "MyMediaKit", targets: ["MyMediaKit"])],
  dependencies: [
    .package(url: "https://github.com/connectrpc/connect-swift.git", exact: "1.2.3"),
    .package(url: "https://github.com/apple/swift-protobuf.git", exact: "1.43.0"),
  ],
  targets: [
    .target(name: "PlayerBridge"),
    .target(
      name: "MyMediaKit",
      dependencies: [
        .target(name: "PlayerBridge", condition: .when(platforms: [.macOS])),
        .product(name: "Connect", package: "connect-swift"),
        .product(name: "SwiftProtobuf", package: "swift-protobuf"),
      ]),
    .executableTarget(name: "MyMedia", dependencies: ["MyMediaKit"]),
    .testTarget(name: "MyMediaKitTests", dependencies: ["MyMediaKit"]),
  ])
