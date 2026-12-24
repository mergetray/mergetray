import AVFoundation
import CoreGraphics
import CoreVideo
import Foundation
import ImageIO

guard CommandLine.arguments.count >= 5 else {
    fputs("Usage: encode_mp4 <frames_dir> <output.mp4> <width> <height> [fps] [bitrate]\n", stderr)
    exit(1)
}

let framesDir = CommandLine.arguments[1]
let outputPath = CommandLine.arguments[2]
let width = Int(CommandLine.arguments[3]) ?? 1920
let height = Int(CommandLine.arguments[4]) ?? 1080
let fps = Int32(CommandLine.arguments.count > 5 ? (Int(CommandLine.arguments[5]) ?? 60) : 60)
let bitrate = CommandLine.arguments.count > 6 ? (Int(CommandLine.arguments[6]) ?? 12_000_000) : 12_000_000

let fm = FileManager.default
let dirURL = URL(fileURLWithPath: framesDir)
let files = try fm.contentsOfDirectory(at: dirURL, includingPropertiesForKeys: nil)
    .filter { ["png", "jpg", "jpeg"].contains($0.pathExtension.lowercased()) }
    .sorted { $0.lastPathComponent < $1.lastPathComponent }

guard !files.isEmpty else {
    fputs("No frames found in \(framesDir)\n", stderr)
    exit(1)
}

let outURL = URL(fileURLWithPath: outputPath)
if fm.fileExists(atPath: outputPath) {
    try fm.removeItem(at: outURL)
}

let writer = try AVAssetWriter(outputURL: outURL, fileType: .mp4)
writer.shouldOptimizeForNetworkUse = true

let videoSettings: [String: Any] = [
    AVVideoCodecKey: AVVideoCodecType.h264,
    AVVideoWidthKey: width,
    AVVideoHeightKey: height,
    AVVideoCompressionPropertiesKey: [
        AVVideoAverageBitRateKey: bitrate,
        AVVideoProfileLevelKey: AVVideoProfileLevelH264HighAutoLevel,
        AVVideoMaxKeyFrameIntervalKey: Int(fps) * 2,
        AVVideoExpectedSourceFrameRateKey: Int(fps),
        AVVideoH264EntropyModeKey: AVVideoH264EntropyModeCABAC,
    ],
]

let input = AVAssetWriterInput(mediaType: .video, outputSettings: videoSettings)
input.expectsMediaDataInRealTime = false

let bufferAttrs: [String: Any] = [
    kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32ARGB,
    kCVPixelBufferWidthKey as String: width,
    kCVPixelBufferHeightKey as String: height,
]
let adaptor = AVAssetWriterInputPixelBufferAdaptor(
    assetWriterInput: input,
    sourcePixelBufferAttributes: bufferAttrs
)

guard writer.canAdd(input) else {
    fputs("Cannot add video input to AVAssetWriter\n", stderr)
    exit(1)
}
writer.add(input)

guard writer.startWriting() else {
    fputs("Failed to start writing: \(writer.error?.localizedDescription ?? "unknown")\n", stderr)
    exit(1)
}
writer.startSession(atSourceTime: .zero)

let colorSpace = CGColorSpace(name: CGColorSpace.sRGB) ?? CGColorSpaceCreateDeviceRGB()
let total = files.count
print("Encoding \(total) frames at \(width)x\(height) @ \(fps)fps -> \(outputPath)")

for (index, fileURL) in files.enumerated() {
    while !input.isReadyForMoreMediaData {
        Thread.sleep(forTimeInterval: 0.002)
    }

    autoreleasepool {
        guard let src = CGImageSourceCreateWithURL(fileURL as CFURL, nil),
              let cgImage = CGImageSourceCreateImageAtIndex(src, 0, nil) else {
            fputs("Failed to load frame \(fileURL.path)\n", stderr)
            exit(1)
        }

        guard let pool = adaptor.pixelBufferPool else {
            fputs("Pixel buffer pool unavailable\n", stderr)
            exit(1)
        }
        var pixelBufferOut: CVPixelBuffer?
        let status = CVPixelBufferPoolCreatePixelBuffer(kCFAllocatorDefault, pool, &pixelBufferOut)
        guard status == kCVReturnSuccess, let pixelBuffer = pixelBufferOut else {
            fputs("Failed to create pixel buffer: \(status)\n", stderr)
            exit(1)
        }

        CVPixelBufferLockBaseAddress(pixelBuffer, [])
        defer { CVPixelBufferUnlockBaseAddress(pixelBuffer, []) }

        guard let baseAddress = CVPixelBufferGetBaseAddress(pixelBuffer),
              let ctx = CGContext(
                data: baseAddress,
                width: width,
                height: height,
                bitsPerComponent: 8,
                bytesPerRow: CVPixelBufferGetBytesPerRow(pixelBuffer),
                space: colorSpace,
                bitmapInfo: CGImageAlphaInfo.noneSkipFirst.rawValue
              ) else {
            fputs("Failed to create CGContext\n", stderr)
            exit(1)
        }

        ctx.interpolationQuality = .high
        ctx.draw(cgImage, in: CGRect(x: 0, y: 0, width: width, height: height))

        let pts = CMTime(value: CMTimeValue(index), timescale: fps)
        if !adaptor.append(pixelBuffer, withPresentationTime: pts) {
            fputs("Failed to append frame \(index): \(writer.error?.localizedDescription ?? "unknown")\n", stderr)
            exit(1)
        }
    }

    if (index + 1) % 120 == 0 || index + 1 == total {
        print("Encoded \(index + 1)/\(total)")
    }
}

input.markAsFinished()
let sem = DispatchSemaphore(value: 0)
writer.finishWriting {
    sem.signal()
}
sem.wait()

if writer.status != .completed {
    fputs("Writer failed: \(writer.error?.localizedDescription ?? "unknown")\n", stderr)
    exit(1)
}
print("Done! Wrote \(outputPath)")
