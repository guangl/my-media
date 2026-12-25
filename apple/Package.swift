// swift-tools-version: 6.0
import PackageDescription

let package = Package(
  name: "MyMedia",
  platforms: [.macOS("27.0"), .iOS("27.2")],
  products: [.library(name: "MyMediaUI", targets: ["MyMediaUI"]), .library(name: "MyMediaKit", targets: ["MyMediaKit"])],
  dependencies: [
    .package(url: "https://github.com/apple/swift-protobuf.git", exact: "1.43.0"),
  ],
  targets: [
    .target(name: "MyMediaUI"),
    .target(name: "MyMediaTransport", dependencies: [
      .product(name: "SwiftProtobuf", package: "swift-protobuf"),
    ]),
    .target(name: "MyMediaAPI", dependencies: [
      "MyMediaTransport",
      .product(name: "SwiftProtobuf", package: "swift-protobuf"),
    ]),
    .target(
      name: "MyMediaKit",
      dependencies: [
        "MyMediaUI", "MyMediaTransport", "MyMediaAPI",
        .product(name: "SwiftProtobuf", package: "swift-protobuf"),
      ],
      linkerSettings: [.linkedFramework("AVKit", .when(platforms: [.macOS]))]),
    .executableTarget(name: "MyMedia", dependencies: ["MyMediaKit"]),
    .testTarget(name: "MyMediaKitTests", dependencies: ["MyMediaKit", "MyMediaUI", "MyMediaTransport", "MyMediaAPI"]),
  ])
