import AVFoundation
import Flutter
import UIKit

@main
@objc class AppDelegate: FlutterAppDelegate, FlutterImplicitEngineDelegate {
  override func application(
    _ application: UIApplication,
    didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]?
  ) -> Bool {
    return super.application(application, didFinishLaunchingWithOptions: launchOptions)
  }

  func didInitializeImplicitFlutterEngine(_ engineBridge: FlutterImplicitEngineBridge) {
    GeneratedPluginRegistrant.register(with: engineBridge.pluginRegistry)
    // The system's own prompt over the app, which a flow's `system:` steps answer.
    guard let registrar = engineBridge.pluginRegistry.registrar(forPlugin: "ExampleDevice") else { return }
    let device = FlutterMethodChannel(name: "example/device", binaryMessenger: registrar.messenger())
    Links.shared.channel = device
    device.setMethodCallHandler { call, result in
      switch call.method {
      case "firstLink":
        result(Links.shared.first)
        Links.shared.first = nil
      case "camera":
        // Asked, then opened once allowed: "allowed" only when a picture came, as a scanner would need.
        AVCaptureDevice.requestAccess(for: .video) { allowed in
          guard allowed else {
            DispatchQueue.main.async { result("denied") }
            return
          }
          CameraCheck.shared.firstFrame { came in
            DispatchQueue.main.async { result(came ? "allowed" : "allowed, but no picture came") }
          }
        }
      case "microphone":
        AVAudioSession.sharedInstance().requestRecordPermission { allowed in
          DispatchQueue.main.async { result(allowed ? "allowed" : "denied") }
        }
      default:
        result(FlutterMethodNotImplemented)
      }
    }
  }
}

/// The links the app is opened with (`rehearse-example://…`), which the app shows.
final class Links {
  static let shared = Links()
  var channel: FlutterMethodChannel?
  /// The one the app was started from, until the app asks for it.
  var first: String?
}

/// The back camera opened until its first picture, then closed: whether one came within 5 seconds.
final class CameraCheck: NSObject, AVCaptureVideoDataOutputSampleBufferDelegate {
  static let shared = CameraCheck()
  private let queue = DispatchQueue(label: "camera")
  private var session: AVCaptureSession?
  private var done: ((Bool) -> Void)?

  func firstFrame(_ then: @escaping (Bool) -> Void) {
    queue.async {
      guard self.session == nil,
        let camera = AVCaptureDevice.default(.builtInWideAngleCamera, for: .video, position: .back),
        let input = try? AVCaptureDeviceInput(device: camera)
      else { return then(false) }
      let session = AVCaptureSession()
      let output = AVCaptureVideoDataOutput()
      guard session.canAddInput(input), session.canAddOutput(output) else { return then(false) }
      session.addInput(input)
      session.addOutput(output)
      output.setSampleBufferDelegate(self, queue: self.queue)
      self.session = session
      self.done = then
      session.startRunning()
      self.queue.asyncAfter(deadline: .now() + 5) { self.finish(false) }
    }
  }

  func captureOutput(_ output: AVCaptureOutput, didOutput sampleBuffer: CMSampleBuffer, from connection: AVCaptureConnection) {
    finish(true)
  }

  /// On the camera's queue.
  private func finish(_ came: Bool) {
    guard let done else { return }
    self.done = nil
    session?.stopRunning()
    session = nil
    done(came)
  }
}
