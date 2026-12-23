import Flutter
import UIKit

class SceneDelegate: FlutterSceneDelegate {
  /// The app started, from a link or not.
  override func scene(
    _ scene: UIScene, willConnectTo session: UISceneSession, options connectionOptions: UIScene.ConnectionOptions
  ) {
    Links.shared.first = connectionOptions.urlContexts.first?.url.absoluteString
    super.scene(scene, willConnectTo: session, options: connectionOptions)
  }

  /// A link while the app runs.
  override func scene(_ scene: UIScene, openURLContexts URLContexts: Set<UIOpenURLContext>) {
    super.scene(scene, openURLContexts: URLContexts)
    if let url = URLContexts.first?.url { Links.shared.channel?.invokeMethod("link", arguments: url.absoluteString) }
  }
}
