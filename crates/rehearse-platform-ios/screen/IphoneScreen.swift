// A wired iPhone's screen, as QuickTime takes it, written to an MP4 until
// this is interrupted: `iphone-screen <iPhone's name> <file.mp4>`.
//
// macOS shows a wired iPhone's screen as a capture device once asked to
// (CoreMediaIO's "allow screen capture devices"). Its frames are encoded as
// H.264, which every browser plays, at most 1600 pixels on the longer side.
// "Recording started" is said once the first frame is in.

import AVFoundation
import CoreMediaIO
import Foundation

let longest = 1600.0

func fail(_ message: String) -> Never {
    FileHandle.standardError.write(Data((message + "\n").utf8))
    exit(1)
}

let args = CommandLine.arguments
guard args.count == 3 else { fail("usage: iphone-screen <iPhone's name> <file.mp4>") }
let name = args[1]
let file = URL(fileURLWithPath: args[2])
try? FileManager.default.removeItem(at: file)

var allowed = CMIOObjectPropertyAddress(
    mSelector: CMIOObjectPropertySelector(kCMIOHardwarePropertyAllowScreenCaptureDevices),
    mScope: CMIOObjectPropertyScope(kCMIOObjectPropertyScopeGlobal),
    mElement: CMIOObjectPropertyElement(kCMIOObjectPropertyElementMain))
var yes: UInt32 = 1
CMIOObjectSetPropertyData(CMIOObjectID(kCMIOObjectSystemObject), &allowed, 0, nil, UInt32(MemoryLayout<UInt32>.size), &yes)

switch AVCaptureDevice.authorizationStatus(for: .video) {
case .denied, .restricted:
    fail("this Mac lets the app Rehearse runs in use no camera, and an iPhone's screen comes as one: allow it in System Settings, Privacy & Security, Camera")
default:
    break
}

/// The iPhone's screen, by its name; the only iPhone's when none has that name.
func screen() -> AVCaptureDevice? {
    let screens = AVCaptureDevice.devices(for: .muxed).filter { $0.modelID == "iOS Device" }
    return screens.first { $0.localizedName == name } ?? (screens.count == 1 ? screens.first : nil)
}

/// Turns frames into the file.
final class Writer: NSObject, AVCaptureVideoDataOutputSampleBufferDelegate {
    private var writer: AVAssetWriter?
    private var input: AVAssetWriterInput?
    private(set) var frames = 0
    private var ending = false
    private let lock = NSLock()

    func captureOutput(_ output: AVCaptureOutput, didOutput sample: CMSampleBuffer, from connection: AVCaptureConnection) {
        lock.lock()
        defer { lock.unlock() }
        if ending { return }
        guard let image = CMSampleBufferGetImageBuffer(sample) else { return }
        let at = CMSampleBufferGetPresentationTimeStamp(sample)
        if writer == nil {
            let (w, h) = (Double(CVPixelBufferGetWidth(image)), Double(CVPixelBufferGetHeight(image)))
            let scale = min(1, longest / max(w, h))
            let even = { (v: Double) in max(2, Int(v * scale) & ~1) }
            guard let made = try? AVAssetWriter(outputURL: file, fileType: .mp4) else { fail("can't write \(file.path)") }
            let video = AVAssetWriterInput(mediaType: .video, outputSettings: [
                AVVideoCodecKey: AVVideoCodecType.h264,
                AVVideoWidthKey: even(w),
                AVVideoHeightKey: even(h),
            ])
            video.expectsMediaDataInRealTime = true
            made.add(video)
            guard made.startWriting() else { fail("can't write \(file.path): \(String(describing: made.error))") }
            made.startSession(atSourceTime: at)
            writer = made
            input = video
        }
        guard let input, input.isReadyForMoreMediaData else { return }
        if input.append(sample) {
            frames += 1
            if frames == 1 { FileHandle.standardError.write(Data("Recording started\n".utf8)) }
        }
    }

    func end(then done: @escaping () -> Void) {
        lock.lock()
        ending = true
        let (writer, input) = (self.writer, self.input)
        lock.unlock()
        guard let writer, let input else { done(); return }
        input.markAsFinished()
        writer.finishWriting(completionHandler: done)
    }
}

var found: AVCaptureDevice?
for _ in 0..<40 {
    found = screen()
    if found != nil { break }
    RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.25))
}
guard let device = found else { fail("macOS shows no screen of an iPhone named \(name): is it plugged in, and unlocked?") }

let session = AVCaptureSession()
guard let source = try? AVCaptureDeviceInput(device: device), session.canAddInput(source) else {
    fail("the iPhone's screen can't be taken: is QuickTime or another app taking it?")
}
session.addInput(source)
let frames = AVCaptureVideoDataOutput()
frames.alwaysDiscardsLateVideoFrames = true
let writer = Writer()
let queue = DispatchQueue(label: "frames")
frames.setSampleBufferDelegate(writer, queue: queue)
guard session.canAddOutput(frames) else { fail("the iPhone's screen gives no frames") }
session.addOutput(frames)
session.startRunning()

signal(SIGINT, SIG_IGN)
let interrupted = DispatchSource.makeSignalSource(signal: SIGINT, queue: .main)
interrupted.setEventHandler {
    session.stopRunning()
    queue.sync {}
    writer.end {
        if writer.frames == 0 {
            try? FileManager.default.removeItem(at: file)
            fail("the iPhone's screen gave no frames")
        }
        exit(0)
    }
}
interrupted.resume()
RunLoop.main.run()
