// swift-tools-version: 6.2
// RiverMindMedia: the app's native voice media (P8.2). WebRTC M140 with
// libmediasoupclient and SFrame hooks on every frame, through the Objective-C
// interface of ../bridge. ../build-apple.sh builds the XCFrameworks it links
// into Frameworks/ (ignored by Git). iOS only: WebRTC.xcframework has no Mac
// slice, so its tests run in the Simulator (../test.sh).
//
// RiverMindVoice is the voice session over it (P8.2 slice 2): voice signalling
// v2, the table's MLS group through RiverMindMLS (../../mls, whose
// build-apple.sh builds its XCFramework) and each epoch's SFrame keys.

import PackageDescription

let package = Package(
    name: "RiverMindMedia",
    platforms: [.iOS(.v26)],
    products: [
        .library(name: "RiverMindMedia", targets: ["RiverMindMedia"]),
        .library(name: "RiverMindVoice", targets: ["RiverMindVoice"]),
    ],
    dependencies: [
        .package(path: "../../RiverMindKit"),
        .package(path: "../RiverMindMLS"),
    ],
    targets: [
        .binaryTarget(name: "WebRTC", path: "Frameworks/WebRTC.xcframework"),
        .binaryTarget(name: "RiverMindMediaCore", path: "Frameworks/RiverMindMedia.xcframework"),
        .target(
            name: "RiverMindMedia",
            dependencies: ["RiverMindMediaCore", "WebRTC"],
            linkerSettings: [.linkedLibrary("c++"), .linkedFramework("AVFoundation")]
        ),
        .target(
            name: "RiverMindVoice",
            dependencies: [
                "RiverMindMedia",
                .product(name: "RiverMindKit", package: "RiverMindKit"),
                .product(name: "RiverMindMLS", package: "RiverMindMLS"),
            ]
        ),
        .testTarget(
            name: "RiverMindVoiceTests",
            dependencies: ["RiverMindVoice", .product(name: "RiverMindKit", package: "RiverMindKit")]
        ),
        .testTarget(
            name: "RiverMindMediaTests",
            dependencies: ["RiverMindMedia", .product(name: "RiverMindKit", package: "RiverMindKit")]
        ),
    ],
    swiftLanguageModes: [.v6]
)
