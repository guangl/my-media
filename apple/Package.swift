// swift-tools-version: 6.0
import PackageDescription

let package = Package(
  name: "MyMedia",
  platforms: [.macOS("27.0"), .iOS("27.2")],
  products: [
    .library(name: "MediaTransferCore", targets: ["MediaTransferCore"]),
    .library(name: "MediaArtworkCore", targets: ["MediaArtworkCore"]),
    .library(name: "MediaPlayerCore", targets: ["MediaPlayerCore"]),
    .library(name: "MyMediaUI", targets: ["MyMediaUI"]),
    .library(name: "MyMediaKit", targets: ["MyMediaKit"]),
  ],
  dependencies: [
    .package(url: "https://github.com/apple/swift-protobuf.git", exact: "1.43.0")
  ],
  targets: [
    .target(name: "MediaTransferCore"),
    .target(name: "MediaArtworkCore"),
    .target(name: "MediaPlayerCore"),
    .target(name: "MyMediaUI", dependencies: ["MediaArtworkCore"]),
    .target(
      name: "MyMediaTransport",
      dependencies: [
        .product(name: "SwiftProtobuf", package: "swift-protobuf")
      ]),
    .target(
      name: "MyMediaAPI",
      dependencies: [
        "MyMediaTransport",
        .product(name: "SwiftProtobuf", package: "swift-protobuf"),
      ]),
    .target(
      name: "MyMediaKit",
      dependencies: [
        "MyMediaUI", "MediaTransferCore", "MediaPlayerCore", "MyMediaTransport",
        "MyMediaAPI",
        .product(name: "SwiftProtobuf", package: "swift-protobuf"),
      ],
      linkerSettings: [.linkedFramework("AVKit", .when(platforms: [.macOS]))]),
    .executableTarget(name: "MyMedia", dependencies: ["MyMediaKit"]),
    .testTarget(
      name: "MediaCoreTests",
      dependencies: ["MediaArtworkCore", "MediaTransferCore", "MediaPlayerCore"]),
    .testTarget(
      name: "MyMediaKitTests",
      dependencies: [
        "MyMediaKit", "MyMediaUI", "MediaTransferCore", "MediaArtworkCore", "MediaPlayerCore",
        "MyMediaTransport", "MyMediaAPI",
      ]),
  ])
