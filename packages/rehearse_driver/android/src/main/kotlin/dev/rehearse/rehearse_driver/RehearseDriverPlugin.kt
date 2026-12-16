package dev.rehearse.rehearse_driver

import android.app.Activity
import android.view.View
import android.view.ViewGroup
import io.flutter.embedding.android.FlutterView
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.embedding.engine.plugins.FlutterPlugin
import io.flutter.embedding.engine.plugins.activity.ActivityAware
import io.flutter.embedding.engine.plugins.activity.ActivityPluginBinding
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel

/**
 * Hands the driver the run's settings from the intent that started the app.
 *
 * Rehearse starts an app with `am start --es REHEARSE_URL … --es REHEARSE_TOKEN …
 * --es REHEARSE_NAME … --esal REHEARSE_ARGS …`. A release build of Flutter passes
 * intent extras to Dart only when the app sent the intent itself, so this reads
 * them here and gives them to Dart when it asks, on the `rehearse_driver` channel.
 *
 * Android does not say who sent an intent unless the sender chooses to, so any
 * app on the device can start a test build with settings of its own: test
 * builds belong on test devices (see Security in DESIGN.md). The driver still
 * dials only the device's own localhost.
 *
 * It also says where the app's Flutter view is on the screen, which the run
 * needs to join what a platform view shows (read from the screen) to the
 * app's tree (in the view's pixels) when the app is not at the screen's
 * corner, as in split screen.
 */
class RehearseDriverPlugin : FlutterPlugin, ActivityAware, MethodChannel.MethodCallHandler {
    private var channel: MethodChannel? = null
    private var settings: Map<String, Any>? = null
    private var engine: FlutterEngine? = null
    private var activity: Activity? = null

    override fun onAttachedToEngine(binding: FlutterPlugin.FlutterPluginBinding) {
        channel = MethodChannel(binding.binaryMessenger, CHANNEL).also { it.setMethodCallHandler(this) }
        engine = binding.flutterEngine
    }

    override fun onDetachedFromEngine(binding: FlutterPlugin.FlutterPluginBinding) {
        channel?.setMethodCallHandler(null)
        channel = null
        engine = null
    }

    override fun onAttachedToActivity(binding: ActivityPluginBinding) {
        activity = binding.activity
        settings = read(binding.activity)
    }

    override fun onReattachedToActivityForConfigChanges(binding: ActivityPluginBinding) {
        activity = binding.activity
        if (settings == null) settings = read(binding.activity)
    }

    override fun onDetachedFromActivityForConfigChanges() {
        activity = null
    }

    override fun onDetachedFromActivity() {
        activity = null
    }

    override fun onMethodCall(call: MethodCall, result: MethodChannel.Result) {
        when (call.method) {
            "launchSettings" -> result.success(settings ?: emptyMap<String, Any>())
            "viewOrigin" -> result.success(viewOrigin())
            else -> result.notImplemented()
        }
    }

    /** Where this engine's Flutter view starts on the screen, `[x, y]` in pixels; null when it isn't shown. */
    private fun viewOrigin(): List<Int>? {
        val root = activity?.window?.decorView ?: return null
        val view = find(root) ?: return null
        val at = IntArray(2)
        view.getLocationOnScreen(at)
        return listOf(at[0], at[1])
    }

    private fun find(v: View): FlutterView? {
        if (v is FlutterView && v.attachedFlutterEngine === engine) return v
        if (v is ViewGroup) {
            for (i in 0 until v.childCount) {
                find(v.getChildAt(i))?.let { return it }
            }
        }
        return null
    }

    private fun read(activity: Activity): Map<String, Any>? {
        val intent = activity.intent ?: return null
        if (!intent.hasExtra(URL)) return null
        val found = mutableMapOf<String, Any>()
        for (key in listOf(URL, TOKEN, NAME)) {
            intent.getStringExtra(key)?.let { found[key] = it }
        }
        intent.getStringArrayListExtra(ARGS)?.let { found[ARGS] = ArrayList(it) }
        return found
    }

    private companion object {
        const val CHANNEL = "rehearse_driver"
        const val URL = "REHEARSE_URL"
        const val TOKEN = "REHEARSE_TOKEN"
        const val NAME = "REHEARSE_NAME"
        const val ARGS = "REHEARSE_ARGS"
    }
}
