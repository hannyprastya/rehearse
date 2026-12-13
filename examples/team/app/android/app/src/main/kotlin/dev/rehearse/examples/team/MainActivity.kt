package dev.rehearse.examples.team

import android.app.KeyguardManager
import android.content.Intent
import io.flutter.embedding.android.FlutterActivity
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.MethodChannel

/**
 * The manager's approval asks for the device's PIN, as an app asks before
 * something that matters: the system's own prompt, which Rehearse answers
 * with `system: pin`. Answers "approved", "not approved" or "no lock".
 */
class MainActivity : FlutterActivity() {
    private var pending: MethodChannel.Result? = null

    override fun configureFlutterEngine(flutterEngine: FlutterEngine) {
        super.configureFlutterEngine(flutterEngine)
        MethodChannel(flutterEngine.dartExecutor.binaryMessenger, "team/device").setMethodCallHandler { call, result ->
            when {
                call.method != "confirm" -> result.notImplemented()
                pending != null -> result.error("busy", "the app is already asking", null)
                else -> confirm(result)
            }
        }
    }

    @Suppress("DEPRECATION")
    private fun confirm(result: MethodChannel.Result) {
        val keyguard = getSystemService(KeyguardManager::class.java)
        val intent = keyguard.createConfirmDeviceCredentialIntent("Approve the leave", "Enter the device's PIN")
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
        if (requestCode == CONFIRM) {
            pending?.success(if (resultCode == RESULT_OK) "approved" else "not approved")
            pending = null
        }
    }

    companion object {
        const val CONFIRM = 7401
    }
}
