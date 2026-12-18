// #2-T3：产物写出（frames.csv / ready.json / seeks.jsonl / latency.jsonl / colorspace.json）。
// 写出全部经串行队列（presented handler 在 Metal 内部队触发，不得直接落盘竞争）。

import Foundation

final class ArtifactWriter {
    private let queue = DispatchQueue(label: "spike.path1.artifacts")
    private var framesHandle: FileHandle?
    private var framesBuffer: [String] = []
    private var seeksLines: [String] = []
    private var latencyLines: [String] = []
    private let sampleDir: String

    init(sampleDir: String) throws {
        self.sampleDir = sampleDir
        try FileManager.default.createDirectory(atPath: sampleDir, withIntermediateDirectories: true)
        let framesPath = URL(fileURLWithPath: sampleDir).appendingPathComponent("frames.csv")
        if FileManager.default.fileExists(atPath: framesPath.path) {
            try FileManager.default.removeItem(at: framesPath)
        }
        FileManager.default.createFile(atPath: framesPath.path, contents: nil)
        framesHandle = try FileHandle(forWritingTo: framesPath)
        framesHandle?.write("presented_at_ns,logical_id,boundary\n".data(using: .utf8)!)
    }

    func appendFrame(_ line: String) {
        queue.async { [self] in
            framesBuffer.append(line)
            if framesBuffer.count >= 256 { flushFramesLocked() }
        }
    }

    func appendSeek(_ dict: [String: Any]) {
        queue.async { [self] in
            if let d = try? JSONSerialization.data(withJSONObject: dict),
               let s = String(data: d, encoding: .utf8) {
                seeksLines.append(s)
            }
        }
    }

    func appendLatency(_ dict: [String: Any]) {
        queue.async { [self] in
            if let d = try? JSONSerialization.data(withJSONObject: dict),
               let s = String(data: d, encoding: .utf8) {
                latencyLines.append(s)
            }
        }
    }

    /// ready.json 原子更新（沿用 #1 ready.json 模式 / mock_player.py 参考实现）
    func updateReady(_ fields: [String: Any]) {
        queue.async { [self] in
            var merged = Self.readyCache
            for (k, v) in fields { merged[k] = v }
            Self.readyCache = merged
            let path = URL(fileURLWithPath: sampleDir).appendingPathComponent("ready.json")
            let tmp = URL(fileURLWithPath: sampleDir).appendingPathComponent("ready.json.tmp")
            guard let d = try? JSONSerialization.data(withJSONObject: merged) else { return }
            try? d.write(to: tmp)
            // rename(2)：原子覆盖（对应 mock 的 os.replace；轮询面永不观测到中间态）
            _ = rename(tmp.path, path.path)
        }
    }

    private static var readyCache: [String: Any] = [:]

    func writeColorspace(_ dict: [String: Any]) {
        queue.async { [self] in
            let path = URL(fileURLWithPath: sampleDir).appendingPathComponent("colorspace.json")
            if let d = try? JSONSerialization.data(withJSONObject: dict, options: [.prettyPrinted, .sortedKeys]) {
                try? d.write(to: path)
            }
        }
    }

    private func flushFramesLocked() {
        guard !framesBuffer.isEmpty, let h = framesHandle else { return }
        let payload = framesBuffer.joined(separator: "\n") + "\n"
        h.write(payload.data(using: .utf8)!)
        framesBuffer.removeAll(keepingCapacity: true)
    }

    /// 场景终态：flush frames.csv 并落 seeks/latency（同步等待队列排空）
    func finish() {
        queue.sync { [self] in
            flushFramesLocked()
            framesHandle?.closeFile()
            framesHandle = nil
            let dir = URL(fileURLWithPath: sampleDir)
            if !seeksLines.isEmpty {
                let p = dir.appendingPathComponent("seeks.jsonl")
                try? (seeksLines.joined(separator: "\n") + "\n").data(using: .utf8)!.write(to: p)
            }
            if !latencyLines.isEmpty {
                let p = dir.appendingPathComponent("latency.jsonl")
                try? (latencyLines.joined(separator: "\n") + "\n").data(using: .utf8)!.write(to: p)
            }
        }
    }
}
