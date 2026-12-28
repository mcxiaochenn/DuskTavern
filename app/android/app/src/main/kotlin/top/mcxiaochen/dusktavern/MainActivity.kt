package top.mcxiaochen.dusktavern

import android.content.ActivityNotFoundException
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.net.Uri
import android.os.Build
import android.provider.Settings
import androidx.core.content.FileProvider
import io.flutter.embedding.android.FlutterActivity
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.MethodChannel
import java.io.File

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

                "getLauncherIcon" -> {
                    result.success(getCurrentLauncherIcon())
                }

                "setLauncherIcon" -> {
                    val variant = call.argument<String>("variant")?.trim().orEmpty()
                    result.success(setLauncherIconVariant(variant))
                }

                "canInstallPackages" -> {
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                        result.success(packageManager.canRequestPackageInstalls())
                    } else {
                        result.success(true)
                    }
                }

                "openInstallPermissionSettings" -> {
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                        try {
                            val intent = Intent(
                                Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                                Uri.parse("package:$packageName"),
                            ).apply {
                                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                            }
                            startActivity(intent)
                            result.success(true)
                        } catch (_: Throwable) {
                            result.success(false)
                        }
                    } else {
                        result.success(true)
                    }
                }

                "installApk" -> {
                    val apkPath = call.argument<String>("path")?.trim().orEmpty()
                    result.success(launchApkInstaller(apkPath))
                }

                "getNetworkTransport" -> {
                    result.success(resolveNetworkTransport())
                }

                else -> result.notImplemented()
            }
        }
    }

    private fun getCurrentLauncherIcon(): String {
        val lightComp = ComponentName(this, "$packageName.LauncherLight")
        val state = packageManager.getComponentEnabledSetting(lightComp)
        return if (state == PackageManager.COMPONENT_ENABLED_STATE_ENABLED) "light" else "dark"
    }

    private fun setLauncherIconVariant(variant: String): Boolean {
        if (variant != "dark" && variant != "light") return false
        return try {
            val darkComp = ComponentName(this, "$packageName.LauncherDark")
            val lightComp = ComponentName(this, "$packageName.LauncherLight")
            packageManager.setComponentEnabledSetting(
                darkComp,
                if (variant == "dark") {
                    PackageManager.COMPONENT_ENABLED_STATE_ENABLED
                } else {
                    PackageManager.COMPONENT_ENABLED_STATE_DISABLED
                },
                PackageManager.DONT_KILL_APP,
            )
            packageManager.setComponentEnabledSetting(
                lightComp,
                if (variant == "light") {
                    PackageManager.COMPONENT_ENABLED_STATE_ENABLED
                } else {
                    PackageManager.COMPONENT_ENABLED_STATE_DISABLED
                },
                PackageManager.DONT_KILL_APP,
            )
            true
        } catch (_: Throwable) {
            false
        }
    }

    private fun launchApkInstaller(apkPath: String): Boolean {
        if (apkPath.isEmpty()) return false
        val apkFile = File(apkPath)
        if (!apkFile.isFile || !apkFile.name.endsWith(".apk", ignoreCase = true)) {
            return false
        }
        return try {
            val uri = FileProvider.getUriForFile(this, "$packageName.updates", apkFile)
            val intent = Intent(Intent.ACTION_VIEW).apply {
                setDataAndType(uri, "application/vnd.android.package-archive")
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            }
            startActivity(intent)
            true
        } catch (_: Throwable) {
            false
        }
    }

    private fun resolveNetworkTransport(): String {
        return try {
            val cm = getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager
                ?: return "unknown"
            val network = cm.activeNetwork ?: return "none"
            val caps = cm.getNetworkCapabilities(network) ?: return "none"
            when {
                caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) -> "wifi"
                caps.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET) -> "ethernet"
                caps.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR) -> "cellular"
                else -> "other"
            }
        } catch (_: Throwable) {
            "unknown"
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
