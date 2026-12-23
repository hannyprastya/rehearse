package dev.rehearse.rehearse_example

import android.Manifest
import android.app.KeyguardManager
import android.content.Intent
import android.content.pm.PackageManager
import io.flutter.embedding.android.FlutterActivity
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.MethodChannel

/**
 * The example's own native side: what makes the system show its screens over
 * the app (a permission dialog, the PIN prompt), for Rehearse's `system:`
 * flows to answer. Each call answers with what the person chose.
 */
class MainActivity : FlutterActivity() {
    private var pending: MethodChannel.Result? = null
    private var channel: MethodChannel? = null

    /** The link the app was started from, until the app asks for it. */
    private var firstLink: String? = null

    override fun configureFlutterEngine(flutterEngine: FlutterEngine) {
        super.configureFlutterEngine(flutterEngine)
        val device = MethodChannel(flutterEngine.dartExecutor.binaryMessenger, "example/device")
        channel = device
        firstLink = intent?.data?.toString()
        device.setMethodCallHandler { call, result ->
            if (call.method == "firstLink") {
                result.success(firstLink)
                firstLink = null
                return@setMethodCallHandler
            }
            if (pending != null) {
                result.error("busy", "the app is already asking", null)
                return@setMethodCallHandler
            }
            when (call.method) {
                "camera" -> askCamera(result)
                "confirm" -> confirm(result)
                else -> result.notImplemented()
            }
        }
    }

    /** A link the app was opened with while it ran (`rehearse-example://…`), shown by the app. */
    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        intent.data?.let { channel?.invokeMethod("link", it.toString()) }
    }

    private fun askCamera(result: MethodChannel.Result) {
        if (checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED) {
            result.success("allowed")
            return
        }
        pending = result
        requestPermissions(arrayOf(Manifest.permission.CAMERA), ASK_CAMERA)
    }

    override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<out String>, grantResults: IntArray) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        if (requestCode == ASK_CAMERA) {
            val allowed = grantResults.isNotEmpty() && grantResults[0] == PackageManager.PERMISSION_GRANTED
            answer(if (allowed) "allowed" else "denied")
        }
    }

    /** The system's own prompt for the device's PIN, as an app asks for it before something that matters. */
    @Suppress("DEPRECATION")
    private fun confirm(result: MethodChannel.Result) {
        val keyguard = getSystemService(KeyguardManager::class.java)
        val intent = keyguard.createConfirmDeviceCredentialIntent("Approve the request", "Enter the device's PIN")
        if (intent == null) {
            result.success("no lock")
            return
        }
        pending = result
        startActivityForResult(intent, CONFIRM)
    }

    @Deprecated("Deprecated in Java")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode == CONFIRM) answer(if (resultCode == RESULT_OK) "approved" else "not approved")
    }

    private fun answer(what: String) {
        pending?.success(what)
        pending = null
    }

    companion object {
        const val ASK_CAMERA = 7301
        const val CONFIRM = 7302
    }
}
