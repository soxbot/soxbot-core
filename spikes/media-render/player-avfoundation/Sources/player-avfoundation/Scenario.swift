// #2-T3：场景配置解析（fixtures/scenarios.json 为唯一真源——采数前登记载体）。

import Foundation

struct ScenarioDoc: Decodable {
    struct Video: Decodable {
        let w: Int
        let h: Int
        let fps: Int
        let segment_seconds: Double
        let segments: Int
        let loops: Int
    }
    struct Jump: Decodable {
        let seq: Int
        let track: Int
        let target_s: Double
        let backward: Bool
        let at_s: Double
    }
    struct ScrubStep: Decodable {
        let step: Int
        let at_ms: Int
        let target_s: Double
    }
    struct S1: Decodable {
        let expected_counted_presentations: Int
        let stable_window_s: [Double]
    }
    struct S2: Decodable {
        let jumps: [Jump]
        let total_s: Double
    }
    struct S3: Decodable {
        let scrub: [ScrubStep]
        let injection_interval_ms: Int
    }

    let video: Video
    let s1: S1
    let s2: S2
    let s3: S3
}

enum ScenarioLoader {
    static func load(path: String) throws -> ScenarioDoc {
        let data = try Data(contentsOf: URL(fileURLWithPath: path))
        return try JSONDecoder().decode(ScenarioDoc.self, from: data)
    }
}
