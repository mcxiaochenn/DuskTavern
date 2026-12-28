package top.mcxiaochen.dusktavern

import android.content.ActivityNotFoundException
import android.content.Intent
import android.net.Uri
import android.os.Build
import io.flutter.embedding.android.FlutterActivity
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.MethodChannel

class MainActivity : FlutterActivity() {
    override fun configureFlutterEngine(flutterEngine: FlutterEngine) {
        super.configureFlutterEngine(flutterEngine)

        MethodChannel(
            flutterEngine.dartExecutor.binaryMessenger,
            "top.mcxiaochen.dusktavern/platform",
        ).setMethodCallHandler { call, result ->
            when (call.method) {
                "getDeviceInfo" -> {
                    result.success(
                        mapOf(
                            "deviceModel" to resolveDeviceModel(),
                            "osVersion" to (Build.VERSION.RELEASE ?: ""),
                            "osBuild" to resolveOsBuild(),
                        ),
                    )
                }

                "openExternalUrl" -> {
                    val rawUrl = call.argument<String>("url")?.trim().orEmpty()
                    val uri = Uri.parse(rawUrl)
                    val scheme = uri.scheme?.lowercase()
                    if (scheme != "https" && scheme != "http") {
                        result.success(false)
                        return@setMethodCallHandler
                    }
                    try {
                        val intent = Intent(Intent.ACTION_VIEW, uri).apply {
                            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                        }
                        startActivity(intent)
                        result.success(true)
                    } catch (_: ActivityNotFoundException) {
                        result.success(false)
                    } catch (_: SecurityException) {
                        result.success(false)
                    }
                }

                else -> result.notImplemented()
            }
        }
    }

    private fun resolveDeviceModel(): String {
        val marketName = readSystemProperty("ro.product.marketname")
            .ifEmpty { readSystemProperty("ro.product.odm.marketname") }
            .ifEmpty { readSystemProperty("ro.product.vendor.marketname") }
        if (marketName.isNotEmpty()) {
            return marketName
        }
        val brand = Build.BRAND?.trim().orEmpty()
        val model = Build.MODEL?.trim().orEmpty()
        if (model.isEmpty()) return brand.ifEmpty { "Android" }
        if (brand.isEmpty() || model.startsWith(brand, ignoreCase = true)) {
            return model
        }
        val capitalizedBrand = brand.replaceFirstChar { it.uppercaseChar() }
        return "$capitalizedBrand $model"
    }

    private fun resolveOsBuild(): String {
        val miOs = readSystemProperty("ro.mi.os.version.name")
        val incremental = Build.VERSION.INCREMENTAL?.trim().orEmpty()
        if (miOs.isNotEmpty()) {
            return if (incremental.isNotEmpty() && !incremental.contains(miOs, ignoreCase = true)) {
                "$miOs ($incremental)"
            } else {
                incremental.ifEmpty { miOs }
            }
        }
        return Build.DISPLAY?.trim().orEmpty().ifEmpty { incremental }
    }

    private fun readSystemProperty(key: String): String {
        return try {
            val clazz = Class.forName("android.os.SystemProperties")
            val getMethod = clazz.getMethod("get", String::class.java, String::class.java)
            (getMethod.invoke(null, key, "") as? String)?.trim().orEmpty()
        } catch (_: Throwable) {
            ""
        }
    }
}
