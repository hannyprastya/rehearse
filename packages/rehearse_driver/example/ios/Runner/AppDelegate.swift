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
    device.setMethodCallHandler { call, result in
      switch call.method {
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
