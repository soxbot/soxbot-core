// swift-tools-version:5.9
// #2-T3：路径 (i) AVFoundation + Metal 最小预览（spike 一次性代码，豁免覆盖率·补偿证据见 issue #2）
import PackageDescription

let package = Package(
    name: "spike-path1",
    targets: [
        .executableTarget(
            name: "player-avfoundation",
            path: "Sources/player-avfoundation"
        )
    ]
)
