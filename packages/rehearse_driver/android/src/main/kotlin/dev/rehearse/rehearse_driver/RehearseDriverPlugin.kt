package dev.rehearse.rehearse_driver

import android.app.Activity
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
 */
class RehearseDriverPlugin : FlutterPlugin, ActivityAware, MethodChannel.MethodCallHandler {
    private var channel: MethodChannel? = null
    private var settings: Map<String, Any>? = null

    override fun onAttachedToEngine(binding: FlutterPlugin.FlutterPluginBinding) {
        channel = MethodChannel(binding.binaryMessenger, CHANNEL).also { it.setMethodCallHandler(this) }
    }

    override fun onDetachedFromEngine(binding: FlutterPlugin.FlutterPluginBinding) {
        channel?.setMethodCallHandler(null)
        channel = null
    }

    override fun onAttachedToActivity(binding: ActivityPluginBinding) {
        settings = read(binding.activity)
    }

    override fun onReattachedToActivityForConfigChanges(binding: ActivityPluginBinding) {
        if (settings == null) settings = read(binding.activity)
    }

    override fun onDetachedFromActivityForConfigChanges() {}

    override fun onDetachedFromActivity() {}

    override fun onMethodCall(call: MethodCall, result: MethodChannel.Result) {
        when (call.method) {
            "launchSettings" -> result.success(settings ?: emptyMap<String, Any>())
            else -> result.notImplemented()
        }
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
