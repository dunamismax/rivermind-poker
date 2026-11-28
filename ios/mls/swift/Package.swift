// swift-tools-version: 6.2
// RiverMindMLS: the app's member of a table's voice MLS group (P5D.9), mls-rs
// through the C interface of ../src/ffi.rs. ../build-apple.sh builds the
// XCFramework it links into Frameworks/ (ignored by Git); RiverMindKit takes it
// as a dependency once the app does voice natively (P5D.10).

import PackageDescription

let package = Package(
    name: "RiverMindMLS",
    platforms: [.iOS(.v26), .macOS(.v26)],
    products: [
        .library(name: "RiverMindMLS", targets: ["RiverMindMLS"])
    ],
    targets: [
        .binaryTarget(name: "RiverMindMLSCore", path: "Frameworks/RiverMindMLS.xcframework"),
        .target(name: "RiverMindMLS", dependencies: ["RiverMindMLSCore"]),
        .testTarget(name: "RiverMindMLSTests", dependencies: ["RiverMindMLS"]),
    ],
    swiftLanguageModes: [.v6]
)
