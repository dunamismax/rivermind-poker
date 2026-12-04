// swift-tools-version: 6.2
// RiverMindMedia: the app's native voice media (P8.2). WebRTC M140 with
// libmediasoupclient and SFrame hooks on every frame, through the Objective-C
// interface of ../bridge. ../build-apple.sh builds the XCFrameworks it links
// into Frameworks/ (ignored by Git). iOS only: WebRTC.xcframework has no Mac
// slice, so its tests run in the Simulator (../test.sh).

import PackageDescription

let package = Package(
    name: "RiverMindMedia",
    platforms: [.iOS(.v26)],
    products: [
        .library(name: "RiverMindMedia", targets: ["RiverMindMedia"])
    ],
    dependencies: [
        .package(path: "../../RiverMindKit")
    ],
    targets: [
        .binaryTarget(name: "WebRTC", path: "Frameworks/WebRTC.xcframework"),
        .binaryTarget(name: "RiverMindMediaCore", path: "Frameworks/RiverMindMedia.xcframework"),
        .target(
            name: "RiverMindMedia",
            dependencies: ["RiverMindMediaCore", "WebRTC"],
            linkerSettings: [.linkedLibrary("c++"), .linkedFramework("AVFoundation")]
        ),
        .testTarget(
            name: "RiverMindMediaTests",
            dependencies: ["RiverMindMedia", .product(name: "RiverMindKit", package: "RiverMindKit")]
        ),
    ],
    swiftLanguageModes: [.v6]
)
